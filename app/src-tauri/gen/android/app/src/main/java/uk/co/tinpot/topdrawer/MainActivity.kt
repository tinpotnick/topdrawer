package uk.co.tinpot.topdrawer

import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.drawable.Drawable
import android.os.Bundle
import android.view.View
import android.view.WindowManager
import androidx.activity.enableEdgeToEdge
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

// What shows behind the system bars: one colour behind the status bar, to
// match the top of the screen being shown, and another behind the rest.
class Bars(var top: Int, var bottom: Int) : Drawable() {
  var topInset = 0
  private val paint = Paint()

  override fun draw(canvas: Canvas) {
    val b = bounds
    paint.color = bottom
    canvas.drawRect(b, paint)
    paint.color = top
    canvas.drawRect(b.left.toFloat(), b.top.toFloat(), b.right.toFloat(), (b.top + topInset).toFloat(), paint)
  }

  override fun setAlpha(alpha: Int) {}
  override fun setColorFilter(filter: ColorFilter?) {}
  @Deprecated("Deprecated in Java")
  override fun getOpacity(): Int = PixelFormat.OPAQUE
}

class MainActivity : TauriActivity() {
  private var bars: Bars? = null

  // Colours for behind the bars, and whether each is light enough to need
  // dark icons on it.
  fun setBars(top: Int, bottom: Int, topLight: Boolean, bottomLight: Boolean) {
    val b = bars ?: return
    b.top = top
    b.bottom = bottom
    b.invalidateSelf()
    val controller = WindowCompat.getInsetsController(window, window.decorView)
    controller.isAppearanceLightStatusBars = topLight
    controller.isAppearanceLightNavigationBars = bottomLight
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Keep the contents out of screenshots and the recent-apps thumbnail.
    // Left off in debug builds so the app can be screenshotted while testing.
    if (!BuildConfig.DEBUG) {
      window.setFlags(WindowManager.LayoutParams.FLAG_SECURE, WindowManager.LayoutParams.FLAG_SECURE)
    }
    // Android draws the app behind the status bar, the navigation bar and
    // the keyboard. Keep the page clear of all three; the window background
    // (the page colour) shows behind the bars.
    val content = findViewById<View>(android.R.id.content)
    val paper = ContextCompat.getColor(this, R.color.paper)
    val behind = Bars(paper, paper)
    bars = behind
    content.background = behind
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      behind.topInset = bars.top
      behind.invalidateSelf()
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }
}
