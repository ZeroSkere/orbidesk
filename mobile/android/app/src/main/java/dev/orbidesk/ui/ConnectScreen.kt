package dev.orbidesk.ui

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp

@Composable
fun ConnectScreen(
    localPeerId: String,
    connecting: Boolean,
    onConnect: (target: String, profile: String, password: String?) -> Unit,
    onCancel: () -> Unit,
) {
    var target by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var profile by remember { mutableStateOf("control") }

    Scaffold { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Text("Orbidesk", style = MaterialTheme.typography.headlineSmall)

            Surface(
                shape = MaterialTheme.shapes.medium,
                tonalElevation = 1.dp,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("THIS DEVICE PEER ID", style = MaterialTheme.typography.labelSmall)
                    Text(
                        localPeerId,
                        style = MaterialTheme.typography.titleLarge.copy(fontFamily = FontFamily.Monospace),
                    )
                }
            }

            OutlinedTextField(
                value = target,
                onValueChange = { target = it },
                label = { Text("Remote Peer ID or host:port") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )

            OutlinedTextField(
                value = password,
                onValueChange = { password = it },
                label = { Text("IT / Temporary Password (optional)") },
                visualTransformation = PasswordVisualTransformation(),
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )

            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("control" to "Control", "view" to "View Only", "it_full" to "IT Full").forEach { (id, label) ->
                    FilterChip(
                        selected = profile == id,
                        onClick = { profile = id },
                        label = { Text(label) },
                    )
                }
            }

            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(
                    onClick = { onConnect(target.trim(), profile, password.ifBlank { null }) },
                    enabled = !connecting && target.isNotBlank(),
                    modifier = Modifier.weight(1f),
                ) {
                    Text(if (connecting) "Connecting E2EE…" else "Connect")
                }
                if (connecting) {
                    OutlinedButton(onClick = onCancel) {
                        Text("Cancel")
                    }
                }
            }
        }
    }
}
