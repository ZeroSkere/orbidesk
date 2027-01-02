import SwiftUI

public struct SessionView: View {
    public let session: MobileSessionState
    public let onPointerMove: (_ xNorm: Float, _ yNorm: Float) -> Void
    public let onTapClick: () -> Void
    public let onToggleInputLock: () -> Void
    public let onSelectMonitor: (_ index: Int) -> Void
    public let onSendHotkey: (_ key: String) -> Void
    public let onDisconnect: () -> Void

    @State private var trackpadMode = true
    @State private var cursorX: Float = 0.5
    @State private var cursorY: Float = 0.5

    private let itKeys = ["Esc", "Tab", "Ctrl", "Alt", "⌘/Win", "Ctrl+Alt+Del", "F1", "F2", "F4", "F5", "F11", "F12"]

    public var body: some View {
        GeometryReader { geo in
            ZStack {
                OrbideskTokens.bgCanvas
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .gesture(
                        DragGesture(minimumDistance: 0)
                            .onChanged { val in
                                let w = max(Float(geo.size.width), 1)
                                let h = max(Float(geo.size.height), 1)
                                if trackpadMode {
                                    cursorX = min(max(cursorX + Float(val.translation.width) / (w * 8), 0), 1)
                                    cursorY = min(max(cursorY + Float(val.translation.height) / (h * 8), 0), 1)
                                } else {
                                    cursorX = min(max(Float(val.location.x) / w, 0), 1)
                                    cursorY = min(max(Float(val.location.y) / h, 0), 1)
                                }
                                onPointerMove(cursorX, cursorY)
                            }
                    )
                    .onTapGesture {
                        onTapClick()
                    }

                VStack {
                    HStack(spacing: 10) {
                        Text("\(session.displayName) · SAS \(session.sasCode) · E#\(session.keyEpoch)")
                            .font(.caption2.monospaced())
                            .foregroundStyle(OrbideskTokens.textPrimary)
                            .lineLimit(1)

                        Button(trackpadMode ? "Trackpad" : "Touch") {
                            trackpadMode.toggle()
                        }
                        .font(.caption.weight(.medium))

                        if session.monitorCount > 1 {
                            Button("M\(session.selectedMonitor + 1)") {
                                onSelectMonitor((session.selectedMonitor + 1) % session.monitorCount)
                            }
                            .font(.caption.monospaced())
                        }

                        Button(session.localInputLocked ? "Unlock" : "Lock") {
                            onToggleInputLock()
                        }
                        .font(.caption.weight(.medium))

                        Button("End", role: .destructive, action: onDisconnect)
                            .font(.caption.weight(.semibold))
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(.ultraThinMaterial)
                    .clipShape(RoundedRectangle(cornerRadius: OrbideskTokens.radiusMd))
                    .padding(.top, 12)

                    Spacer()

                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(itKeys, id: \.self) { key in
                                Button(key) {
                                    onSendHotkey(key)
                                }
                                .font(.caption2.monospaced())
                                .padding(.horizontal, 8)
                                .padding(.vertical, 5)
                                .background(.ultraThinMaterial)
                                .clipShape(RoundedRectangle(cornerRadius: OrbideskTokens.radiusSm))
                            }
                        }
                        .padding(.horizontal, 12)
                    }
                    .padding(.bottom, 12)
                }
            }
        }
    }
}
