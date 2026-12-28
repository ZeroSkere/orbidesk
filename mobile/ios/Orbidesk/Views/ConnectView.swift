import SwiftUI

public struct ConnectView: View {
    public let localPeerId: String
    public let connecting: Bool
    public let onConnect: (_ target: String, _ profile: String, _ password: String?) -> Void
    public let onCancel: () -> Void

    @State private var target: String = ""
    @State private var password: String = ""
    @State private var profile: String = "control"

    public var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("THIS DEVICE PEER ID")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(OrbideskTokens.textSecondary)
                    Text(localPeerId)
                        .font(.title2.monospaced().weight(.semibold))
                        .foregroundStyle(OrbideskTokens.textPrimary)
                }
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(OrbideskTokens.bgSubtle)
                .clipShape(RoundedRectangle(cornerRadius: OrbideskTokens.radiusMd))
                .overlay(
                    RoundedRectangle(cornerRadius: OrbideskTokens.radiusMd)
                        .stroke(OrbideskTokens.borderSubtle, lineWidth: 1)
                )

                TextField("Remote Peer ID or host:port", text: $target)
                    .textFieldStyle(.roundedBorder)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()

                SecureField("IT / Temporary Password (optional)", text: $password)
                    .textFieldStyle(.roundedBorder)

                Picker("Profile", selection: $profile) {
                    Text("Control").tag("control")
                    Text("View Only").tag("view")
                    Text("IT Full").tag("it_full")
                }
                .pickerStyle(.segmented)

                HStack(spacing: 10) {
                    Button {
                        onConnect(
                            target.trimmingCharacters(in: .whitespacesAndNewlines),
                            profile,
                            password.isEmpty ? nil : password
                        )
                    } label: {
                        Text(connecting ? "Connecting E2EE…" : "Connect")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(OrbideskTokens.accent)
                    .disabled(connecting || target.trimmingCharacters(in: .whitespaces).isEmpty)

                    if connecting {
                        Button("Cancel", role: .cancel, action: onCancel)
                            .buttonStyle(.bordered)
                    }
                }

                Spacer()
            }
            .padding(16)
            .background(OrbideskTokens.bgCanvas.ignoresSafeArea())
            .navigationTitle("Orbidesk")
        }
    }
}
