package app.thingy.mobile

// Dictation written on the phone: the page's recording goes into the system's on-device
// recognizer, and its words come back. The sound never leaves the phone.
// `build.rs` copies this file into the generated project.

import android.app.Activity
import android.content.Intent
import android.media.AudioFormat
import android.os.Build
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.speech.ModelDownloadListener
import android.speech.RecognitionListener
import android.speech.RecognitionSupport
import android.speech.RecognitionSupportCallback
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.util.Base64
import androidx.annotation.RequiresApi
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.IOException
import java.io.OutputStream
import java.util.concurrent.Executors

/** The rate of the page's recording. */
private const val RATE = 16_000

@InvokeArg
class LanguageArgs {
  lateinit var language: String
}

@InvokeArg
class StartArgs {
  var id: Long = 0
  lateinit var language: String
  lateinit var events: Channel
}

@InvokeArg
class AudioArgs {
  var id: Long = 0
  lateinit var pcm: String
}

@InvokeArg
class SessionArgs {
  var id: Long = 0
}

@TauriPlugin
class SpeechPlugin(private val activity: Activity) : Plugin(activity) {
  private class Session(val id: Long, val recognizer: SpeechRecognizer, val heard: ParcelFileDescriptor, val sound: OutputStream)

  /** The dictation running, at most one. Changed on the main thread only. */
  @Volatile
  private var session: Session? = null

  /**
   * Answers about languages and downloads them. Kept once made: Android closes the speech
   * service a moment after its last user lets go, and cuts off a request made meanwhile.
   */
  private var service: SpeechRecognizer? = null

  /** Sound is written on one thread, which keeps it in order and off the main thread. */
  private val writer = Executors.newSingleThreadExecutor()

  /** The languages the phone can write, or `supported: false`. */
  @Command
  fun languages(invoke: Invoke) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || !available()) {
      invoke.resolve(JSObject().apply { put("supported", false) })
      return
    }

    activity.runOnUiThread { readLanguages(invoke) }
  }

  /** Downloads a language. Resolves with `ready: false` when the phone will do it later. */
  @Command
  fun download(invoke: Invoke) {
    val language = invoke.parseArgs(LanguageArgs::class.java).language
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || !available()) {
      invoke.reject("This phone cannot write speech itself.")
      return
    }

    activity.runOnUiThread { downloadLanguage(invoke, language) }
  }

  /** Starts writing `language`, ending a dictation that runs. */
  @Command
  fun start(invoke: Invoke) {
    val args = invoke.parseArgs(StartArgs::class.java)
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || !available()) {
      invoke.reject("This phone cannot write speech itself.")
      return
    }

    activity.runOnUiThread {
      try {
        begin(args)
        invoke.resolve()
      } catch (error: Exception) {
        invoke.reject("The phone's speech recognition did not start.", error)
      }
    }
  }

  /** Takes the next sound; resolves once the recognizer has room for more. */
  @Command
  fun audio(invoke: Invoke) {
    val args = invoke.parseArgs(AudioArgs::class.java)
    val sound = session?.takeIf { it.id == args.id }?.sound

    writer.execute {
      try {
        sound?.write(Base64.decode(args.pcm, Base64.DEFAULT))
        invoke.resolve()
      } catch (error: IOException) {
        invoke.reject("The phone's speech recognition stopped listening.", error)
      }
    }
  }

  /** The speech ended: the last words still come. */
  @Command
  fun finish(invoke: Invoke) {
    val id = invoke.parseArgs(SessionArgs::class.java).id
    session?.takeIf { it.id == id }?.let(::closeSound)
    invoke.resolve()
  }

  /** Lets go of the recognizer. A newer dictation is left alone. */
  @Command
  fun release(invoke: Invoke) {
    val id = invoke.parseArgs(SessionArgs::class.java).id
    activity.runOnUiThread {
      if (session?.id == id) end()
      invoke.resolve()
    }
  }

  @RequiresApi(Build.VERSION_CODES.S)
  private fun available() = SpeechRecognizer.isOnDeviceRecognitionAvailable(activity)

  @RequiresApi(Build.VERSION_CODES.TIRAMISU)
  private fun languageService() = service
    ?: SpeechRecognizer.createOnDeviceSpeechRecognizer(activity).also { service = it }

  @RequiresApi(Build.VERSION_CODES.TIRAMISU)
  private fun readLanguages(invoke: Invoke) {
    languageService().checkRecognitionSupport(asked(null), activity.mainExecutor, object : RecognitionSupportCallback {
      override fun onSupportResult(support: RecognitionSupport) {
        invoke.resolve(JSObject().apply {
          put("supported", true)
          put("installed", JSArray(support.installedOnDeviceLanguages))
          put("downloadable", JSArray(support.supportedOnDeviceLanguages))
        })
      }

      override fun onError(error: Int) {
        invoke.reject("The phone did not list its speech languages (error $error).")
      }
    })
  }

  @RequiresApi(Build.VERSION_CODES.TIRAMISU)
  private fun downloadLanguage(invoke: Invoke, language: String) {
    val recognizer = languageService()
    val answer = { ready: Boolean ->
      invoke.resolve(JSObject().apply { put("ready", ready) })
    }

    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
      // Android 13 does not say how a download goes.
      recognizer.triggerModelDownload(asked(language))
      answer(false)
      return
    }

    recognizer.triggerModelDownload(asked(language), activity.mainExecutor, object : ModelDownloadListener {
      override fun onProgress(percent: Int) {}
      override fun onSuccess() = answer(true)
      override fun onScheduled() = answer(false)
      override fun onError(error: Int) {
        invoke.reject("The phone could not download the language (error $error).")
      }
    })
  }

  @RequiresApi(Build.VERSION_CODES.TIRAMISU)
  private fun begin(args: StartArgs) {
    end()

    val (heard, sound) = ParcelFileDescriptor.createPipe()
    val recognizer = SpeechRecognizer.createOnDeviceSpeechRecognizer(activity)
    session = Session(args.id, recognizer, heard, ParcelFileDescriptor.AutoCloseOutputStream(sound))
    recognizer.setRecognitionListener(Listener(args.events))

    recognizer.startListening(asked(args.language).apply {
      putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
      putExtra(RecognizerIntent.EXTRA_ENABLE_FORMATTING, RecognizerIntent.FORMATTING_OPTIMIZE_QUALITY)
      // One session from the first sound to the last, whatever the pauses.
      putExtra(RecognizerIntent.EXTRA_SEGMENTED_SESSION, RecognizerIntent.EXTRA_AUDIO_SOURCE)
      putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE, heard)
      putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_CHANNEL_COUNT, 1)
      putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_ENCODING, AudioFormat.ENCODING_PCM_16BIT)
      putExtra(RecognizerIntent.EXTRA_AUDIO_SOURCE_SAMPLING_RATE, RATE)
    })
  }

  private fun asked(language: String?) = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
    putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
    if (language != null) putExtra(RecognizerIntent.EXTRA_LANGUAGE, language)
  }

  private fun end() {
    val ended = session ?: return
    session = null
    ended.recognizer.destroy()
    // A write that waits for room ends once nobody can read it.
    ended.heard.close()
    closeSound(ended)
  }

  /** Closes the sound after what is still being written. */
  private fun closeSound(of: Session) {
    writer.execute {
      try {
        of.sound.close()
      } catch (_: IOException) {
        // The recognizer let go of it first.
      }
    }
  }

  /** Sends on what the recognizer hears. The words go to the app only, never to the log. */
  private class Listener(private val events: Channel) : RecognitionListener {
    override fun onReadyForSpeech(params: Bundle?) = send("ready")
    override fun onPartialResults(results: Bundle?) = words(results)?.let { send("partial", it) } ?: Unit
    override fun onSegmentResults(results: Bundle) = words(results)?.let { send("words", it) } ?: Unit
    override fun onEndOfSegmentedSession() = send("done")

    /** Some recognizers end a session as a plain one. */
    override fun onResults(results: Bundle?) {
      words(results)?.let { send("words", it) }
      send("done")
    }

    override fun onError(error: Int) = events.send(JSObject().apply {
      put("kind", "failed")
      put("reason", when (error) {
        SpeechRecognizer.ERROR_NO_MATCH, SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> "silence"
        SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED, SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE -> "language"
        SpeechRecognizer.ERROR_RECOGNIZER_BUSY -> "busy"
        SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "microphone"
        else -> "other"
      })
      put("code", error)
    })

    override fun onBeginningOfSpeech() {}
    override fun onRmsChanged(rmsdB: Float) {}
    override fun onBufferReceived(buffer: ByteArray?) {}
    override fun onEndOfSpeech() {}
    override fun onEvent(eventType: Int, params: Bundle?) {}

    private fun words(results: Bundle?): String? =
      results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()

    private fun send(kind: String, text: String? = null) = events.send(JSObject().apply {
      put("kind", kind)
      if (text != null) put("text", text)
    })
  }
}
