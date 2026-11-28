package io.github.mightyx3n.zeropad

import android.os.Bundle
import android.system.Os
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.WindowManager
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.libsdl.app.HIDDeviceManager
import org.libsdl.app.SDL
import org.libsdl.app.SDLControllerManager

/**
 * ZeroPad on Android: the Tauri web UI plus SDL3 for controllers.
 *
 * SDL normally runs inside its own SDLActivity. Here the app is a Tauri activity, so this class
 * does the parts of SDLActivity that controllers need: load libSDL3.so (its JNI_OnLoad registers
 * SDL's Java side), set up SDL's Java classes, open SDL's USB/Bluetooth HID manager (Steam
 * Controller, DualSense, ... read directly), and pass controller key/motion events to SDL.
 */
class MainActivity : TauriActivity() {
  companion object {
    init {
      System.loadLibrary("SDL3")
    }
  }

  private var hid: HIDDeviceManager? = null

  override fun onCreate(savedInstanceState: Bundle?) {
    // Before the Rust side starts (in super.onCreate): where to keep sign-in and settings, and the
    // test controller hook when started by the end-to-end test.
    Os.setenv("ZEROPAD_DATA_DIR", filesDir.absolutePath, true)
    intent?.getStringExtra("zeropad_test_pad_port")?.let { Os.setenv("ZEROPAD_TEST_PAD_PORT", it, true) }
    intent?.getStringExtra("zeropad_mock")?.let { Os.setenv("ZEROPAD_MOCK", it, true) }

    SDL.setupJNI()
    SDL.initialize()
    SDL.setContext(this)
    hid = HIDDeviceManager.acquire(this)

    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // The game is on the TV; keep this screen from locking while ZeroPad is open.
    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    // Keep the app out from under the status bar, navigation bar and camera cut-out (Android
    // draws apps edge to edge); the space around shows the app's background colour.
    val content = findViewById<android.view.View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { v, insets ->
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime())
      v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
    // Back goes to the home screen and leaves ZeroPad (and the Xbox session) running, instead of
    // closing it by surprise in the middle of a game.
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        moveTaskToBack(true)
      }
    })
  }

  override fun onResume() {
    super.onResume()
    hid?.setFrozen(false)
  }

  override fun onDestroy() {
    hid?.let { HIDDeviceManager.release(it) }
    hid = null
    super.onDestroy()
  }

  /** Controller buttons go to SDL (ZeroPad turns them into Xbox input and app navigation). */
  override fun dispatchKeyEvent(event: KeyEvent): Boolean {
    val id = event.deviceId
    if (SDLControllerManager.isDeviceSDLJoystick(id)) {
      val handled = when (event.action) {
        KeyEvent.ACTION_DOWN -> SDLControllerManager.onNativePadDown(id, event.keyCode, event.scanCode)
        KeyEvent.ACTION_UP -> SDLControllerManager.onNativePadUp(id, event.keyCode, event.scanCode)
        else -> false
      }
      if (handled) return true
    }
    return super.dispatchKeyEvent(event)
  }

  /** Controller sticks and triggers go to SDL. */
  override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
    val src = event.source
    if ((src and InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK ||
      (src and InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD) {
      if (SDLControllerManager.handleJoystickMotionEvent(event)) return true
    }
    return super.dispatchGenericMotionEvent(event)
  }
}
