package app.thingy.mobile

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.view.View
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override val handleBackNavigation: Boolean = false

  private companion object {
    /// Whether this process has made a web view, and so has loaded Tauri's plugins.
    var pluginsLoaded = false
  }

  private var webView: WebView? = null
  private val backCallback = object : OnBackPressedCallback(false) {
    override fun handleOnBackPressed() {
      webView?.evaluateJavascript("window.__thingyHandleBack && window.__thingyHandleBack()", null)
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
    webView.addJavascriptInterface(object {
      @JavascriptInterface
      fun setEnabled(enabled: Boolean) {
        runOnUiThread { backCallback.isEnabled = enabled }
      }
    }, "__thingyAndroidBack")

    // A plugin reads the link that started the process only. A later activity hands its own over.
    if (pluginsLoaded && intent.action == Intent.ACTION_VIEW) getPluginManager().onNewIntent(intent)
    pluginsLoaded = true
  }

  // A plugin that still loads reads the activity's intent, so a new link has to be in it.
  override fun onNewIntent(intent: Intent) {
    setIntent(intent)
    super.onNewIntent(intent)
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
    )
    // A link opens once. Android hands the same intent again to an activity it makes
    // anew, and to one started from the recent apps.
    if (savedInstanceState != null || intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) {
      intent.data = null
    }
    super.onCreate(savedInstanceState)
    onBackPressedDispatcher.addCallback(this, backCallback)
    val root = window.decorView.findViewById<View>(android.R.id.content)
    root.setBackgroundColor(Color.parseColor("#111113"))
    ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      // The padding keeps the page clear of them, so the web view must not add them again.
      WindowInsetsCompat.CONSUMED
    }
  }
}
