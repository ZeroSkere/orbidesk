package dev.orbidesk.ui

import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import dev.orbidesk.core.MobileSessionState

@Composable
fun SessionScreen(
    session: MobileSessionState,
    onSurfaceReady: (SurfaceHolder) -> Unit,
    onPointerMove: (Float, Float) -> Unit,
    onTapClick: () -> Unit,
    onToggleInputLock: () -> Unit,
    onSelectMonitor: (Int) -> Unit,
    onSendHotkey: (String) -> Unit = {},
    onDisconnect: () -> Unit,
) {
    var trackpadMode by remember { mutableStateOf(true) }
    var cursorX by remember { mutableFloatStateOf(0.5f) }
    var cursorY by remember { mutableFloatStateOf(0.5f) }
    val itKeys = remember {
        listOf("Esc", "Tab", "Ctrl", "Alt", "Win", "Ctrl+Alt+Del", "F1", "F2", "F4", "F5", "F11", "F12")
    }

    Box(modifier = Modifier.fillMaxSize()) {
        AndroidView(
            modifier = Modifier
                .fillMaxSize()
                .pointerInput(trackpadMode) {
                    detectTapGestures(onTap = { pos ->
                        if (!trackpadMode) {
                            cursorX = (pos.x / size.width.coerceAtLeast(1)).coerceIn(0f, 1f)
                            cursorY = (pos.y / size.height.coerceAtLeast(1)).coerceIn(0f, 1f)
                            onPointerMove(cursorX, cursorY)
                        }
                        onTapClick()
                    })
                }
                .pointerInput(trackpadMode) {
                    detectDragGestures { change, dragAmount ->
                        change.consume()
                        if (trackpadMode) {
                            cursorX = (cursorX + dragAmount.x / size.width.coerceAtLeast(1)).coerceIn(0f, 1f)
                            cursorY = (cursorY + dragAmount.y / size.height.coerceAtLeast(1)).coerceIn(0f, 1f)
                        } else {
                            cursorX = (change.position.x / size.width.coerceAtLeast(1)).coerceIn(0f, 1f)
                            cursorY = (change.position.y / size.height.coerceAtLeast(1)).coerceIn(0f, 1f)
                        }
                        onPointerMove(cursorX, cursorY)
                    }
                },
            factory = { ctx ->
                SurfaceView(ctx).apply {
                    holder.addCallback(object : SurfaceHolder.Callback {
                        override fun surfaceCreated(holder: SurfaceHolder) = onSurfaceReady(holder)
                        override fun surfaceChanged(holder: SurfaceHolder, f: Int, w: Int, h: Int) {}
                        override fun surfaceDestroyed(holder: SurfaceHolder) {}
                    })
                }
            },
        )

        // Compact floating session toolbar (< 6% viewport)
        Surface(
            tonalElevation = 4.dp,
            shape = MaterialTheme.shapes.medium,
            modifier = Modifier
                .align(Alignment.TopCenter)
                .padding(top = 12.dp, start = 12.dp, end = 12.dp),
        ) {
            Row(
                modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "${session.displayName} · SAS ${session.sasCode} · E#${session.keyEpoch}",
                    style = MaterialTheme.typography.labelSmall,
                )
                TextButton(onClick = { trackpadMode = !trackpadMode }) {
                    Text(if (trackpadMode) "Trackpad" else "Touch")
                }
                if (session.monitorCount > 1) {
                    TextButton(onClick = { onSelectMonitor((session.selectedMonitor + 1) % session.monitorCount) }) {
                        Text("M${session.selectedMonitor + 1}")
                    }
                }
                TextButton(onClick = onToggleInputLock) {
                    Text(if (session.localInputLocked) "Unlock" else "Lock")
                }
                Button(
                    onClick = onDisconnect,
                    colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error),
                ) {
                    Text("End")
                }
            }
        }

        // Bottom accessory IT Key Bar (Esc, Tab, Ctrl, Alt, Win, Ctrl+Alt+Del, F1-F12)
        Surface(
            tonalElevation = 4.dp,
            shape = MaterialTheme.shapes.medium,
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .padding(bottom = 12.dp, start = 12.dp, end = 12.dp),
        ) {
            Row(
                modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                itKeys.forEach { key ->
                    OutlinedButton(
                        onClick = { onSendHotkey(key) },
                        contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                    ) {
                        Text(key, style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
        }
    }
}
