package app.thingy.mobile

// Files the assistant sent: opens one in another app, or saves a copy to Downloads. Rust has
// put the file in the app's cache. `android.ts` copies this file into the generated project.

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ContentValues
import android.content.Intent
import android.os.Build
import android.provider.MediaStore
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import java.io.File
import java.io.IOException
import kotlin.concurrent.thread

@InvokeArg
class SentFileArgs {
  lateinit var path: String
  lateinit var name: String
  lateinit var mime: String
}

@TauriPlugin
class FilesPlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun open(invoke: Invoke) {
    val args = invoke.parseArgs(SentFileArgs::class.java)
    try {
      val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", File(args.path))
      val view = Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, args.mime)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      activity.startActivity(view)
      invoke.resolve()
    } catch (_: ActivityNotFoundException) {
      invoke.reject("No app on this phone opens it. Save it instead.")
    } catch (error: Exception) {
      invoke.reject("It could not be opened.", error)
    }
  }

  @Command
  fun save(invoke: Invoke) {
    val args = invoke.parseArgs(SentFileArgs::class.java)
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
      invoke.reject("Saving needs Android 10 or newer.")
      return
    }

    thread {
      val store = activity.contentResolver
      // Pending until it is whole, so no other app reads half a file.
      val row = ContentValues().apply {
        put(MediaStore.Downloads.DISPLAY_NAME, args.name)
        put(MediaStore.Downloads.MIME_TYPE, args.mime)
        put(MediaStore.Downloads.IS_PENDING, 1)
      }
      val uri = store.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, row)
      if (uri == null) {
        invoke.reject("Downloads is not available.")
        return@thread
      }

      try {
        val output = store.openOutputStream(uri) ?: throw IOException("no stream")
        output.use { to -> File(args.path).inputStream().use { it.copyTo(to) } }
        store.update(uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        invoke.resolve()
      } catch (error: Exception) {
        store.delete(uri, null, null)
        invoke.reject("It could not be saved.", error)
      }
    }
  }
}
