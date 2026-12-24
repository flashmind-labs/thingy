package app.thingy.mobile

// An HTML dashboard: the page the assistant wrote, in a WebView of its own. Nothing of Tauri is
// in it: the page reaches native code only through `thingyNative`, as text that Rust checks.
// `android.ts` copies this file into the generated project.

import android.annotation.SuppressLint
import android.app.Activity
import android.app.Dialog
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.SystemClock
import android.util.Base64
import android.view.GestureDetector
import android.view.Gravity
import android.view.MotionEvent
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowManager
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

private const val POLICY =
  "default-src * data: blob: 'unsafe-inline' 'unsafe-eval'; " +
    "frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'"
private const val MAX_MESSAGE = 65536
private const val TAP_MILLIS = 1000L
private const val FILE_SECONDS = 60L

@InvokeArg
class OpenArgs {
  lateinit var page: String
  lateinit var title: String
  var dark: Boolean = true
  lateinit var events: Channel
}

@InvokeArg
class FileArgs {
  lateinit var page: String
  var request: Int = 0
  var status: Int = 500
  lateinit var mime: String
  lateinit var data: String
}

@InvokeArg
class PostArgs {
  lateinit var page: String
  lateinit var message: String
}

@InvokeArg
class LinkArgs {
  lateinit var page: String
  lateinit var url: String
}

@TauriPlugin
class DashboardPlugin(private val activity: Activity) : Plugin(activity) {
  @Volatile private var shown: DashboardPage? = null

  private fun page(id: String) = shown?.takeIf { it.id == id }

  @Command
  fun open(invoke: Invoke) {
    val args = invoke.parseArgs(OpenArgs::class.java)
    activity.runOnUiThread {
      if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
        invoke.reject("Update Android System WebView to open this dashboard.")
        return@runOnUiThread
      }
      try {
        shown?.close()
        shown = DashboardPage(activity, args)
        invoke.resolve()
      } catch (error: Exception) {
        invoke.reject("This dashboard could not be opened.", error)
      }
    }
  }

  @Command
  fun file(invoke: Invoke) {
    val args = invoke.parseArgs(FileArgs::class.java)
    page(args.page)?.file(args.request, args.status, args.mime, Base64.decode(args.data, Base64.DEFAULT))
    invoke.resolve()
  }

  @Command
  fun post(invoke: Invoke) {
    val args = invoke.parseArgs(PostArgs::class.java)
    activity.runOnUiThread { page(args.page)?.post(args.message) }
    invoke.resolve()
  }

  @Command
  fun link(invoke: Invoke) {
    val args = invoke.parseArgs(LinkArgs::class.java)
    activity.runOnUiThread { page(args.page)?.external(Uri.parse(args.url)) }
    invoke.resolve()
  }
}

@SuppressLint("SetJavaScriptEnabled", "ClickableViewAccessibility")
private class DashboardPage(private val activity: Activity, args: OpenArgs) {
  val id = args.page
  private val events = args.events
  // A host of its own for each opening, so pages share no cookies or storage.
  private val host = "$id.thingyboard.invalid"
  private val start = "https://$host/index.html"
  private val files = ConcurrentHashMap<Int, CompletableFuture<WebResourceResponse>>()
  private val requests = AtomicInteger()
  private var reply: JavaScriptReplyProxy? = null
  private var tapped = 0L
  @Volatile private var closed = false

  private val dialog = Dialog(
    activity,
    if (args.dark) android.R.style.Theme_DeviceDefault_NoActionBar
    else android.R.style.Theme_DeviceDefault_Light_NoActionBar,
  )
  private val web = WebView(activity)

  init {
    web.settings.apply {
      javaScriptEnabled = true
      allowFileAccess = false
      allowContentAccess = false
      setGeolocationEnabled(false)
      setSupportMultipleWindows(false)
    }

    // A tap, and not a scroll, lets the page open one link.
    val taps = GestureDetector(activity, object : GestureDetector.SimpleOnGestureListener() {
      override fun onSingleTapUp(event: MotionEvent): Boolean {
        tapped = SystemClock.uptimeMillis()
        return false
      }
    })
    web.setOnTouchListener { _, event ->
      taps.onTouchEvent(event)
      false
    }

    WebViewCompat.addWebMessageListener(web, "thingyNative", setOf("https://$host")) {
        _, message, _, isMainFrame, proxy ->
      if (isMainFrame && message.type == WebMessageCompat.TYPE_STRING) {
        val data = message.data
        if (data != null && data.length <= MAX_MESSAGE) {
          reply = proxy
          events.send(JSObject().apply {
            put("event", "message")
            put("data", data)
          })
        }
      }
    }

    web.webViewClient = object : WebViewClient() {
      override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
        val url = request.url
        val ours = url.scheme == "https" && url.host == host
        // Form posts skip shouldOverrideUrlLoading: nothing else loads as the page.
        if (request.isForMainFrame && !(ours && url.path == "/index.html")) {
          return response(204, "text/plain", ByteArray(0))
        }
        return if (ours) serve(url.path.orEmpty().removePrefix("/")) else null
      }

      override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
        if (request.isForMainFrame && request.url.toString().substringBefore('#') == start) return false
        if (request.isForMainFrame && request.hasGesture()) external(request.url)
        return true
      }

      override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
        close()
        return true
      }
    }

    show(args.title)
    web.loadUrl(start)
  }

  private fun show(title: String) {
    val close = Button(activity, null, android.R.attr.borderlessButtonStyle).apply {
      text = "Close"
      setOnClickListener { close() }
    }
    val chat = Button(activity, null, android.R.attr.borderlessButtonStyle).apply {
      text = "Chat"
      setOnClickListener {
        events.send(JSObject().apply { put("event", "chat") })
        close()
      }
    }
    val name = TextView(activity).apply {
      text = title
      textSize = 16f
      maxLines = 1
    }
    val header = LinearLayout(activity).apply {
      gravity = Gravity.CENTER_VERTICAL
      addView(close, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
      addView(name, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
      addView(chat, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
    }
    val root = LinearLayout(activity).apply {
      orientation = LinearLayout.VERTICAL
      addView(header, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
      addView(web, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
    }
    ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime(),
      )
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }

    dialog.setContentView(root)
    dialog.setOnDismissListener { release() }
    dialog.window?.apply {
      setLayout(MATCH_PARENT, MATCH_PARENT)
      setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
    }
    dialog.show()
  }

  /// Asks Rust for a file of this dashboard. Runs on a WebView thread, which may wait.
  private fun serve(path: String): WebResourceResponse {
    val request = requests.incrementAndGet()
    val answer = CompletableFuture<WebResourceResponse>()
    files[request] = answer
    return try {
      if (!closed) {
        events.send(JSObject().apply {
          put("event", "file")
          put("request", request)
          put("path", path)
        })
      }
      answer.get(if (closed) 0 else FILE_SECONDS, TimeUnit.SECONDS)
    } catch (error: Exception) {
      response(504, "text/plain", "The file did not arrive.".toByteArray())
    } finally {
      files.remove(request)
    }
  }

  fun file(request: Int, status: Int, mime: String, data: ByteArray) {
    files[request]?.complete(response(status, mime, data))
  }

  private fun response(status: Int, mime: String, data: ByteArray) = WebResourceResponse(
    mime,
    "utf-8",
    status,
    if (status < 300) "OK" else "Failed",
    mapOf(
      "Content-Security-Policy" to POLICY,
      "X-Content-Type-Options" to "nosniff",
      "Cache-Control" to "no-store",
    ),
    data.inputStream(),
  )

  fun post(message: String) {
    if (!closed) reply?.postMessage(message)
  }

  /// Opens a web link in the browser, once for each tap.
  fun external(url: Uri) {
    val scheme = url.scheme?.lowercase()
    if (closed || (scheme != "http" && scheme != "https")) return
    // The page's own address exists only here: no browser can open it.
    if (url.host == host) return
    if (tapped == 0L || SystemClock.uptimeMillis() - tapped > TAP_MILLIS) return
    tapped = 0
    try {
      activity.startActivity(Intent(Intent.ACTION_VIEW, url).addCategory(Intent.CATEGORY_BROWSABLE))
    } catch (_: ActivityNotFoundException) {
    }
  }

  fun close() {
    dialog.dismiss()
    release()
  }

  private fun release() {
    if (closed) return
    closed = true
    files.values.forEach { it.complete(response(404, "text/plain", ByteArray(0))) }
    (web.parent as? LinearLayout)?.removeView(web)
    web.destroy()
  }
}
