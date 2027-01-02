package dev.orbidesk.host

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.graphics.Path
import android.view.accessibility.AccessibilityEvent
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Opt-in AccessibilityService enabling remote touch injection on Android Host devices.
 * Strictly gated by `sessionInputAuthorized` (default false) so gestures are ignored
 * unless an authenticated E2EE session with `input_control == true` is active.
 */
class OrbideskAccessibilityService : AccessibilityService() {

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        // Zero background spying: Orbidesk never logs or exfiltrates accessibility events.
    }

    override fun onInterrupt() {
        sessionInputAuthorized.set(false)
    }

    fun injectTap(xPx: Float, yPx: Float): Boolean {
        if (!sessionInputAuthorized.get()) return false
        val path = Path().apply { moveTo(xPx, yPx) }
        val stroke = GestureDescription.StrokeDescription(path, 0L, 45L)
        return dispatchGesture(
            GestureDescription.Builder().addStroke(stroke).build(),
            null,
            null,
        )
    }

    companion object {
        val sessionInputAuthorized = AtomicBoolean(false)
    }
}
