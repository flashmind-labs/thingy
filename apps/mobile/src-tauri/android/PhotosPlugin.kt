package app.thingy.mobile

// The phone's own pictures, newest first, for the grid that Photos opens in the message box.
// `build.rs` copies this file into the generated project.

import android.Manifest
import android.app.Activity
import android.content.ContentUris
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.util.Base64
import android.util.Size
import androidx.annotation.RequiresApi
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.ByteArrayOutputStream
import java.util.concurrent.Executors
import kotlin.math.max

private const val MEDIA = "media"
private const val STORAGE = "storage"
private const val PAGE = 60

/** Above this, the system's thumbnails are too coarse and the picture itself is read. */
private const val THUMBNAIL = 512

/** The largest JPEG sent: the server takes 2 MiB of base64, with its `data:` prefix. */
private const val MAX_JPEG_BYTES = 1500 * 1024

@InvokeArg
class PageArgs {
  /** The last picture of the page before, or null for the newest. */
  var after: PhotoMark? = null
}

@InvokeArg
class PhotoMark {
  var id: Long = 0
  var added: Long = 0
}

@InvokeArg
class PhotoArgs {
  var id: Long = 0
  var side: Int = 0
}

@TauriPlugin(
  permissions = [
    Permission(
      strings = [Manifest.permission.READ_MEDIA_IMAGES, "android.permission.READ_MEDIA_VISUAL_USER_SELECTED"],
      alias = MEDIA
    ),
    Permission(strings = [Manifest.permission.READ_EXTERNAL_STORAGE], alias = STORAGE)
  ]
)
class PhotosPlugin(private val activity: Activity) : Plugin(activity) {
  private val readers = Executors.newFixedThreadPool(4)

  @Command
  fun list(invoke: Invoke) {
    when {
      Build.VERSION.SDK_INT < Build.VERSION_CODES.Q -> refuse(invoke)
      allowed() -> page(invoke)
      Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU -> requestPermissionForAlias(MEDIA, invoke, "answered")
      else -> requestPermissionForAlias(STORAGE, invoke, "answered")
    }
  }

  @PermissionCallback
  fun answered(invoke: Invoke) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && allowed()) page(invoke) else refuse(invoke)
  }

  /** A picture as a JPEG data URI, at most `side` pixels on its longest side. */
  @Command
  fun read(invoke: Invoke) {
    val args = invoke.parseArgs(PhotoArgs::class.java)
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
      invoke.reject("Needs Android 10 or newer.")
      return
    }

    readers.execute {
      try {
        val uri = ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, args.id)
        val picture = bitmap(uri, args.side)
        val bytes = ByteArrayOutputStream()
        for (quality in intArrayOf(85, 65, 45)) {
          bytes.reset()
          picture.compress(Bitmap.CompressFormat.JPEG, quality, bytes)
          if (bytes.size() <= MAX_JPEG_BYTES) break
        }
        picture.recycle()
        val data = Base64.encodeToString(bytes.toByteArray(), Base64.NO_WRAP)
        invoke.resolve(JSObject().apply { put("url", "data:image/jpeg;base64,$data") })
      } catch (error: Exception) {
        invoke.reject("The picture could not be read.", error)
      }
    }
  }

  private fun refuse(invoke: Invoke) {
    invoke.resolve(JSObject().apply { put("access", "none") })
  }

  /** The user may share only some pictures, which counts: the list then has only those. */
  private fun allowed(): Boolean {
    val any = when {
      Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE ->
        listOf(Manifest.permission.READ_MEDIA_IMAGES, Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED)
      Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU -> listOf(Manifest.permission.READ_MEDIA_IMAGES)
      else -> listOf(Manifest.permission.READ_EXTERNAL_STORAGE)
    }
    return any.any { ContextCompat.checkSelfPermission(activity, it) == PackageManager.PERMISSION_GRANTED }
  }

  private fun page(invoke: Invoke) {
    val after = invoke.parseArgs(PageArgs::class.java).after
    val id = MediaStore.Images.Media._ID
    val added = MediaStore.Images.Media.DATE_ADDED

    readers.execute {
      try {
        val photos = JSArray()
        val where = after?.let { "$added < ? OR ($added = ? AND $id < ?)" }
        val marks = after?.let { arrayOf("${it.added}", "${it.added}", "${it.id}") }
        val rows = activity.contentResolver.query(
          MediaStore.Images.Media.EXTERNAL_CONTENT_URI, arrayOf(id, added), where, marks, "$added DESC, $id DESC"
        )
        var more = false
        rows?.use {
          while (it.moveToNext()) {
            if (photos.length() == PAGE) {
              more = true
              break
            }
            photos.put(JSObject().apply {
              put("id", it.getLong(0))
              put("added", it.getLong(1))
            })
          }
        }

        invoke.resolve(JSObject().apply {
          put("access", "allowed")
          put("photos", photos)
          put("more", more)
        })
      } catch (error: Exception) {
        invoke.reject("The pictures could not be listed.", error)
      }
    }
  }

  @RequiresApi(Build.VERSION_CODES.Q)
  private fun bitmap(uri: Uri, side: Int): Bitmap {
    val store = activity.contentResolver
    if (side <= THUMBNAIL) return store.loadThumbnail(uri, Size(side, side), null)

    return ImageDecoder.decodeBitmap(ImageDecoder.createSource(store, uri)) { decoder, info, _ ->
      // The encoder cannot read a bitmap that lives in the graphics memory.
      decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
      val longest = max(info.size.width, info.size.height)
      if (longest > side) {
        decoder.setTargetSize(
          max(1, info.size.width * side / longest), max(1, info.size.height * side / longest)
        )
      }
    }
  }
}
