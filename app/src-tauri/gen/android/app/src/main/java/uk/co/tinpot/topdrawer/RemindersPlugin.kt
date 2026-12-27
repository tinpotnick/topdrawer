package uk.co.tinpot.topdrawer

import android.Manifest
import android.app.Activity
import android.app.AlarmManager
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONArray

@InvokeArg
class RemindersArgs {
  // A JSON list of { id, at, title, body }.
  lateinit var items: String
}

// Reminders that speak when the app is shut (SPEC.md §14.6). The app hands
// over what to say and when; the phone's own alarm clock does the rest, so
// no network is involved.
//
// What is handed over is kept outside the sealed store, in the app's private
// settings, because it must be readable while the store is locked and after
// a restart. It is an item's title and a date, never one of its details.
@TauriPlugin
class RemindersPlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun set(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(RemindersArgs::class.java)
      val items = JSONArray(args.items)
      Reminders.replace(activity.applicationContext, items)
      invoke.resolve(JSObject())
    } catch (e: Exception) {
      invoke.reject("The reminders could not be set.")
    }
  }

  private fun allowed() = Build.VERSION.SDK_INT < 33 ||
    activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

  // Whether the phone will show what is set. The interface asks for leave
  // at a moment that explains itself, not as soon as the app opens.
  @Command
  fun allowed(invoke: Invoke) {
    val out = JSObject()
    out.put("allowed", allowed())
    invoke.resolve(out)
  }

  @Command
  fun ask(invoke: Invoke) {
    if (!allowed()) activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 71)
    invoke.resolve(JSObject())
  }
}

object Reminders {
  private const val STORE = "reminders"
  private const val KEY = "items"
  const val CHANNEL = "reminders"

  private fun saved(context: Context): JSONArray =
    try {
      JSONArray(context.getSharedPreferences(STORE, Context.MODE_PRIVATE).getString(KEY, "[]"))
    } catch (e: Exception) {
      JSONArray()
    }

  private fun pending(context: Context, id: Int, title: String, body: String): PendingIntent {
    val intent = Intent(context, ReminderReceiver::class.java)
      .putExtra("id", id).putExtra("title", title).putExtra("body", body)
    return PendingIntent.getBroadcast(context, id, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
  }

  fun replace(context: Context, items: JSONArray) {
    val alarms = context.getSystemService(Context.ALARM_SERVICE) as AlarmManager
    val old = saved(context)
    for (i in 0 until old.length()) alarms.cancel(pending(context, old.getJSONObject(i).getInt("id"), "", ""))
    context.getSharedPreferences(STORE, Context.MODE_PRIVATE).edit().putString(KEY, items.toString()).apply()
    schedule(context)
  }

  // Also run after a restart, which forgets every alarm.
  fun schedule(context: Context) {
    val alarms = context.getSystemService(Context.ALARM_SERVICE) as AlarmManager
    val items = saved(context)
    val now = System.currentTimeMillis()
    for (i in 0 until items.length()) {
      val item = items.getJSONObject(i)
      val at = item.getLong("at")
      // One that fell due while the phone was off is said now.
      val due = if (at < now) now + 5000 else at
      if (at < now - 3L * 24 * 3600 * 1000) continue
      // Inexact on purpose: the hour does not matter, and it needs no permission.
      alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, due, pending(context, item.getInt("id"), item.getString("title"), item.getString("body")))
    }
  }

  fun forget(context: Context, id: Int) {
    val items = saved(context)
    val kept = JSONArray()
    for (i in 0 until items.length()) if (items.getJSONObject(i).getInt("id") != id) kept.put(items.getJSONObject(i))
    context.getSharedPreferences(STORE, Context.MODE_PRIVATE).edit().putString(KEY, kept.toString()).apply()
  }
}

class ReminderReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    if (intent.action == Intent.ACTION_BOOT_COMPLETED) {
      Reminders.schedule(context)
      return
    }
    val id = intent.getIntExtra("id", 0)
    val title = intent.getStringExtra("title") ?: return
    Reminders.forget(context, id)
    val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    if (Build.VERSION.SDK_INT >= 26) {
      manager.createNotificationChannel(NotificationChannel(Reminders.CHANNEL, "Reminders", NotificationManager.IMPORTANCE_DEFAULT))
    }
    val open = PendingIntent.getActivity(context, 0,
      Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    val notice = NotificationCompat.Builder(context, Reminders.CHANNEL)
      .setSmallIcon(R.drawable.ic_reminder)
      .setContentTitle(title)
      .setContentText(intent.getStringExtra("body") ?: "")
      .setContentIntent(open)
      .setAutoCancel(true)
      .build()
    try {
      manager.notify(id, notice)
    } catch (e: SecurityException) {
      // Notifications are switched off for the app; the app still shows it.
    }
  }
}
