package dev.topdrawer.app

import android.app.Activity
import android.content.ClipData
import android.content.Intent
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
class ShareArgs {
  lateinit var name: String
  lateinit var data: String
}

// Hands a file to the share sheet, so it can go by whatever app the person
// picks. The file is sealed before it gets here. It waits in the app's cache
// only until the next one is shared.
@TauriPlugin
class FilesPlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun share(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(ShareArgs::class.java)
      val dir = File(activity.cacheDir, "out")
      dir.deleteRecursively()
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
      invoke.resolve(JSObject())
    } catch (e: Exception) {
      invoke.reject("The file could not be shared.")
    }
  }
}
