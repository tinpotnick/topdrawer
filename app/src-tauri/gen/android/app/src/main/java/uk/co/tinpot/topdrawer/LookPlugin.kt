package uk.co.tinpot.topdrawer

import android.app.Activity
import android.graphics.Color
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class BarsArgs {
  // Colours as #rrggbb.
  lateinit var top: String
  lateinit var bottom: String
  var topLight: Boolean = true
  var bottomLight: Boolean = true
}

// Lets the interface say what colour belongs behind the system bars, so
// they match the screen being shown.
@TauriPlugin
class LookPlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun bars(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(BarsArgs::class.java)
      val top = Color.parseColor(args.top)
      val bottom = Color.parseColor(args.bottom)
      activity.runOnUiThread { (activity as? MainActivity)?.setBars(top, bottom, args.topLight, args.bottomLight) }
      invoke.resolve(JSObject())
    } catch (e: Exception) {
      invoke.reject("The colours could not be set.")
    }
  }

  // The back button on the first screen: the app goes to the background,
  // as any app does. It is not closed.
  @Command
  fun leave(invoke: Invoke) {
    activity.runOnUiThread { activity.moveTaskToBack(true) }
    invoke.resolve(JSObject())
  }
}
