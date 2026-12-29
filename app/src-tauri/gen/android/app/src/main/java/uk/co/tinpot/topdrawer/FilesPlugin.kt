package uk.co.tinpot.topdrawer

import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.webkit.WebView
import android.util.Base64
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File

@InvokeArg
class ViewArgs {
  lateinit var url: String
}

@InvokeArg
class OpenArgs {
  lateinit var name: String
  lateinit var mime: String
  lateinit var data: String
}

@InvokeArg
class ShareArgs {
  lateinit var name: String
  lateinit var data: String
  // Not locked: anyone could read it, so it is kept for a shorter time.
  var plain: Boolean = false
}

// Files in and out. Out: hands a file to the share sheet, so it can go by
// whatever app the person picks. The app cannot know when the other app has
// finished reading it (an email app reads an attachment when the email is
// sent), so the copy waits in the app's cache for a while and is then
// removed: an hour for a locked file, ten minutes for one that is not. It
// also goes when the next file is shared, and old ones go when the app
// starts.
//
// In: a file the app was opened with ("Open with" or "Share" in another
// app) is read into memory and waits for the interface to take it, which it
// does once the store is unlocked. Whether it is a Top Drawer file at all is
// for the store to say. Nothing is written to disk.
@TauriPlugin
class FilesPlugin(private val activity: Activity) : Plugin(activity) {
  private var waiting: ByteArray? = null
  // Why a file the app was opened with could not be read. Said once, so
  // that opening a file never ends with nothing on the screen.
  private var problem: String? = null
  private var seen: Intent? = null

  override fun load(webView: WebView) {
    clean()
    read(activity.intent)
  }

  private fun outDir(plain: Boolean) = File(activity.cacheDir, if (plain) "out-plain" else "out")

  // Remove shared files that have had their time.
  private fun clean() {
    val now = System.currentTimeMillis()
    for ((plain, keep) in listOf(false to KEEP_LOCKED, true to KEEP_PLAIN)) {
      outDir(plain).listFiles()?.forEach { if (now - it.lastModified() >= keep) it.delete() }
    }
  }

  override fun onNewIntent(intent: Intent) {
    read(intent)
  }

  @Suppress("DEPRECATION")
  private fun read(intent: Intent?) {
    if (intent == null || intent === seen) return
    val uri: Uri? = when (intent.action) {
      Intent.ACTION_VIEW -> intent.data
      Intent.ACTION_SEND ->
        if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        else intent.getParcelableExtra(Intent.EXTRA_STREAM)
      else -> null
    }
    seen = intent
    if (intent.action != Intent.ACTION_VIEW && intent.action != Intent.ACTION_SEND) return
    waiting = null
    problem = null
    if (uri == null || uri.scheme != "content") {
      problem = "unreadable"
      return
    }
    try {
      val stream = activity.contentResolver.openInputStream(uri)
      if (stream == null) {
        problem = "unreadable"
        return
      }
      stream.use {
        // One more than the most allowed, to tell "too large" from "just fits".
        val bytes = ByteArray(LARGEST + 1)
        var have = 0
        while (have < bytes.size) {
          val n = it.read(bytes, have, bytes.size - have)
          if (n < 0) break
          have += n
        }
        when {
          have == 0 -> problem = "empty"
          have > LARGEST -> problem = "large"
          else -> waiting = bytes.copyOf(have)
        }
      }
    } catch (_: Exception) {
      problem = "unreadable"
    }
  }

  @Command
  fun take(invoke: Invoke) {
    val out = JSObject()
    waiting?.let { out.put("data", Base64.encodeToString(it, Base64.NO_WRAP or Base64.URL_SAFE or Base64.NO_PADDING)) }
    problem?.let { out.put("problem", it) }
    waiting = null
    problem = null
    invoke.resolve(out)
  }

  companion object {
    // A sync file with a kept backup inside can be large; this is far more.
    const val LARGEST = 16 * 1024 * 1024
    const val KEEP_LOCKED = 60L * 60 * 1000
    const val KEEP_PLAIN = 10L * 60 * 1000
  }

  /// Hand an address to whatever browser the phone uses. The app does not
  /// fetch anything itself, and has no permission to.
  @Command
  fun view(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(ViewArgs::class.java)
      val intent = Intent(Intent.ACTION_VIEW, Uri.parse(args.url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      activity.startActivity(intent)
      invoke.resolve(JSObject())
    } catch (e: Exception) {
      invoke.reject("There is no browser on this phone to open the link.")
    }
  }

  /// Hand an attached file to whatever app on the phone shows that kind
  /// of file. It is not locked, so the copy is kept as briefly as one
  /// that is exported.
  @Command
  fun open(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(OpenArgs::class.java)
      outDir(false).deleteRecursively()
      outDir(true).deleteRecursively()
      val dir = outDir(true)
      dir.mkdirs()
      val file = File(dir, File(args.name).name)
      file.writeBytes(Base64.decode(args.data, Base64.NO_WRAP or Base64.URL_SAFE or Base64.NO_PADDING))
      val uri = FileProvider.getUriForFile(activity, activity.packageName + ".fileprovider", file)
      val view = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, args.mime)
        clipData = ClipData.newRawUri(null, uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
      }
      Handler(Looper.getMainLooper()).postDelayed({ clean() }, KEEP_PLAIN + 1000)
      try {
        activity.startActivity(view)
      } catch (e: Exception) {
        file.delete()
        invoke.reject("No app on this phone opens that kind of file.")
        return
      }
      invoke.resolve(JSObject())
    } catch (e: Exception) {
      invoke.reject("The file could not be opened.")
    }
  }

  @Command
  fun share(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(ShareArgs::class.java)
      outDir(false).deleteRecursively()
      outDir(true).deleteRecursively()
      val dir = outDir(args.plain)
      dir.mkdirs()
      val file = File(dir, File(args.name).name)
      file.writeBytes(Base64.decode(args.data, Base64.NO_WRAP or Base64.URL_SAFE or Base64.NO_PADDING))
      val uri = FileProvider.getUriForFile(activity, activity.packageName + ".fileprovider", file)
      val send = Intent(Intent.ACTION_SEND).apply {
        type = "application/octet-stream"
        putExtra(Intent.EXTRA_STREAM, uri)
        clipData = ClipData.newRawUri(null, uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      activity.startActivity(Intent.createChooser(send, null))
      val keep = if (args.plain) KEEP_PLAIN else KEEP_LOCKED
      Handler(Looper.getMainLooper()).postDelayed({ clean() }, keep + 1000)
      invoke.resolve(JSObject())
    } catch (e: Exception) {
      invoke.reject("The file could not be shared.")
    }
  }
}
