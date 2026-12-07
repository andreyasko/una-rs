#if canImport(SwiftUI)
import SwiftUI
import UnaCore

#if os(iOS)
import UIKit

extension UIDevice {
    static let deviceDidShakeNotification = Notification.Name("unaDeviceDidShakeNotification")
}

extension UIWindow {
    open override func motionEnded(_ motion: UIEvent.EventSubtype, with event: UIEvent?) {
        if motion == .motionShake {
            NotificationCenter.default.post(name: UIDevice.deviceDidShakeNotification, object: nil)
        }
        super.motionEnded(motion, with: event)
    }
}
#endif

public struct DeviceShakeModifier: ViewModifier {
    let action: () -> Void

    public func body(content: Content) -> some View {
        #if os(iOS)
        content.onReceive(NotificationCenter.default.publisher(for: UIDevice.deviceDidShakeNotification)) { _ in
            action()
        }
        #else
        content
        #endif
    }
}

public extension View {
    func onDeviceShake(perform action: @escaping () -> Void) -> some View {
        modifier(DeviceShakeModifier(action: action))
    }
}

/// Shake-to-open Operator Console showing live Hot Mode config state,
/// digest-bound agent approvals, and local/fixture transport switching.
public struct OperatorConsoleView: View {
    public let session: AppSessionModel

    @Environment(\.dismiss) private var dismiss
    @State private var urlDraft: String = ""
    @State private var fixtureDraft: Bool = false

    public init(session: AppSessionModel) {
        self.session = session
    }

    public var body: some View {
        NavigationStack {
            List {
                Section("Hot Mode Configuration") {
                    LabeledContent("Site", value: session.config.site.name)
                    LabeledContent("Revision", value: "v\(session.config.revision)")
                    LabeledContent("Source", value: session.configSource.rawValue)
                    LabeledContent("Realtime WS", value: session.realtimeState.label)
                    LabeledContent("Pending Outbox", value: "\(session.pendingWritesCount)")
                    LabeledContent("Server", value: session.config.server)
                    LabeledContent("Modules", value: "\(session.config.modules.count)")
                    LabeledContent("Runtime Types", value: "\(session.config.types.count)")
                    if let etag = session.configETag {
                        LabeledContent("ETag", value: etag)
                    }

                    Button {
                        Task { await session.forceHotModeRefresh() }
                    } label: {
                        Label("Force Hot Mode Refresh", systemImage: "bolt.horizontal.circle")
                            .frame(minHeight: UnaMetrics.controlSmall)
                    }

                    if session.pendingWritesCount > 0 {
                        Button {
                            Task { _ = await session.drainOutbox() }
                        } label: {
                            Label("Drain Offline Outbox", systemImage: "arrow.triangle.2.circlepath")
                                .frame(minHeight: UnaMetrics.controlSmall)
                        }
                    }
                }

                Section("Offline Sync & Cache") {
                    LabeledContent("Storage Engine", value: session.storageEngineName)
                    LabeledContent("Sync Cursor", value: session.syncCursor ?? "None")
                    LabeledContent("Cached Feed Items", value: "\(session.cachedFeedCount)")
                    LabeledContent("Pending Outbox", value: "\(session.pendingWritesCount)")
                    Button("Clear Local Cache", role: .destructive) {
                        Task { await session.clearLocalCache() }
                    }
                    .frame(minHeight: UnaMetrics.controlSmall)
                }

                Section("Pending Agent Approvals (\(session.pendingApprovals.count))") {
                    if session.pendingApprovals.isEmpty {
                        Text("No pending high-severity approvals.")
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(session.pendingApprovals) { approval in
                            VStack(alignment: .leading, spacing: UnaMetrics.space2) {
                                HStack {
                                    Text(approval.toolName)
                                        .font(.caption.monospaced().weight(.semibold))
                                        .padding(.horizontal, UnaMetrics.space2)
                                        .padding(.vertical, 2)
                                        .background(Color.accentColor.opacity(0.14))
                                        .clipShape(Capsule())
                                    Spacer()
                                    Text(approval.status.rawValue)
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                                Text(approval.summary)
                                    .font(.subheadline)
                                Text(approval.digest)
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                                    .truncationMode(.middle)

                                HStack(spacing: UnaMetrics.space3) {
                                    Button("Approve") {
                                        Task { await session.decideApproval(approval, approve: true) }
                                    }
                                    .buttonStyle(.borderedProminent)
                                    .frame(minHeight: UnaMetrics.controlSmall)

                                    Button("Reject", role: .destructive) {
                                        Task { await session.decideApproval(approval, approve: false) }
                                    }
                                    .buttonStyle(.bordered)
                                    .frame(minHeight: UnaMetrics.controlSmall)
                                }
                                .padding(.top, UnaMetrics.space1)
                            }
                            .padding(.vertical, UnaMetrics.space1)
                        }
                    }
                }

                Section("Connection") {
                    Toggle("Use In-Process Fixture", isOn: $fixtureDraft)
                    if !fixtureDraft {
                        TextField("Server URL", text: $urlDraft)
                            #if os(iOS)
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                            #endif
                            .autocorrectionDisabled()
                    }
                    Button("Apply & Reconnect") {
                        Task {
                            await session.reconfigure(
                                serverURLString: urlDraft,
                                useFixtureMode: fixtureDraft
                            )
                        }
                    }
                    .frame(minHeight: UnaMetrics.controlSmall)
                }

                if let error = session.lastError {
                    Section("Diagnostics") {
                        Text(error)
                            .font(.footnote)
                            .foregroundStyle(.red)
                    }
                }
            }
            .navigationTitle("Operator Console")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .onAppear {
                urlDraft = session.serverURLString
                fixtureDraft = session.useFixtureMode
            }
        }
    }
}
#endif
