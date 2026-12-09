package dev.topdrawer.spike

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import android.webkit.WebView
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.security.MessageDigest
import java.security.SecureRandom
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

// Transport spike: records every file handed to the app via "Open with" or
// "Share", and can push a test bundle out through the share sheet.
@TauriPlugin
class SpikePlugin(private val activity: Activity) : Plugin(activity) {
  private val log = ArrayList<JSObject>()
  private var lastIntent: Intent? = null

  override fun load(webView: WebView) {
    record(activity.intent, "app was closed (cold start)")
  }

  override fun onNewIntent(intent: Intent) {
    record(intent, "app was already running")
  }

  private fun hex(bytes: ByteArray) = bytes.joinToString("") { "%02x".format(it) }
  private fun sha256(bytes: ByteArray) = hex(MessageDigest.getInstance("SHA-256").digest(bytes))

  @Suppress("DEPRECATION")
  private fun record(intent: Intent?, how: String) {
    if (intent == null || intent === lastIntent) return
    val action = intent.action ?: return
    val uri: Uri? = when (action) {
      Intent.ACTION_VIEW -> intent.data
      Intent.ACTION_SEND ->
        if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
        else intent.getParcelableExtra(Intent.EXTRA_STREAM)
      else -> return
    }
    lastIntent = intent

    val e = JSObject()
    e.put("when", SimpleDateFormat("HH:mm:ss", Locale.US).format(Date()))
    e.put("how", how)
    e.put("action", action.substringAfterLast('.'))
    e.put("intentType", intent.type)
    e.put("from", uri?.authority)
    e.put("scheme", uri?.scheme)
    if (uri == null) {
      e.put("error", "intent carried no file")
      log.add(e)
      return
    }
    try {
      val resolver = activity.contentResolver
      e.put("resolverType", resolver.getType(uri))
      var name: String? = uri.lastPathSegment
      try {
        resolver.query(uri, null, null, null, null)?.use { c ->
          if (c.moveToFirst()) {
            val i = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            if (i >= 0) name = c.getString(i)
          }
        }
      } catch (_: Exception) {}
      e.put("name", name)
      val bytes = resolver.openInputStream(uri)?.use { it.readBytes() }
      if (bytes == null) {
        e.put("error", "could not open the file")
      } else {
        e.put("size", bytes.size)
        e.put("sha256", sha256(bytes))
        e.put("magicOk", bytes.size >= 4 && String(bytes, 0, 4, Charsets.US_ASCII) == "TDR1")
      }
    } catch (ex: Exception) {
      e.put("error", ex.javaClass.simpleName + ": " + ex.message)
    }
    log.add(e)
  }

  @Command
  fun received(invoke: Invoke) {
    val arr = JSArray()
    for (e in log) arr.put(e)
    val out = JSObject()
    out.put("items", arr)
    invoke.resolve(out)
  }

  @Command
  fun shareTestFile(invoke: Invoke) {
    try {
      val bytes = ByteArray(4096)
      SecureRandom().nextBytes(bytes)
      "TDR1".toByteArray(Charsets.US_ASCII).copyInto(bytes)
      val dir = File(activity.cacheDir, "share").apply { mkdirs() }
      val stamp = SimpleDateFormat("yyyyMMdd-HHmmss", Locale.US).format(Date())
      val file = File(dir, "sync-$stamp.topdrawer")
      file.writeBytes(bytes)
      val uri = FileProvider.getUriForFile(activity, activity.packageName + ".fileprovider", file)
      val send = Intent(Intent.ACTION_SEND).apply {
        type = "application/octet-stream"
        putExtra(Intent.EXTRA_STREAM, uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      activity.runOnUiThread {
        activity.startActivity(Intent.createChooser(send, "Send sync bundle"))
      }
      val out = JSObject()
      out.put("name", file.name)
      out.put("size", bytes.size)
      out.put("sha256", sha256(bytes))
      invoke.resolve(out)
    } catch (ex: Exception) {
      invoke.reject(ex.javaClass.simpleName + ": " + ex.message)
    }
  }
}
