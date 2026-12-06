#if canImport(SwiftUI)
import SwiftUI
import UnaCore

/// Universal server-driven page renderer for `ResolvedPage`.
public struct UNAPageView: View {
    public let page: ResolvedPage
    public let onSubmitForm: (FormSpec, [String: JSONValue]) async throws -> Void

    public init(
        page: ResolvedPage,
        onSubmitForm: @escaping (FormSpec, [String: JSONValue]) async throws -> Void
    ) {
        self.page = page
        self.onSubmitForm = onSubmitForm
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: UnaMetrics.space4) {
                ForEach(page.cells.filter { !$0.blocks.isEmpty }) { cell in
                    ForEach(cell.blocks) { block in
                        BlockContentView(block: block, onSubmitForm: onSubmitForm)
                    }
                }
            }
            .padding(UnaMetrics.space4)
        }
        .background(Color.unaCanvas)
    }
}

/// Renders a single `ResolvedBlock`, gracefully handling unknown future kinds.
public struct BlockContentView: View {
    public let block: ResolvedBlock
    public let onSubmitForm: (FormSpec, [String: JSONValue]) async throws -> Void

    public init(
        block: ResolvedBlock,
        onSubmitForm: @escaping (FormSpec, [String: JSONValue]) async throws -> Void
    ) {
        self.block = block
        self.onSubmitForm = onSubmitForm
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: UnaMetrics.space3) {
            HStack(spacing: UnaMetrics.space2) {
                Image(systemName: UnaIcons.sfSymbol(for: block.icon))
                    .foregroundStyle(.tint)
                    .imageScale(.medium)
                    .accessibilityHidden(true)
                Text(block.displayTitle)
                    .font(.headline)
                Spacer(minLength: 0)
            }

            if let description = block.description, !description.isEmpty {
                Text(description)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }

            if let error = block.error, !error.isEmpty {
                Label(error, systemImage: "exclamationmark.triangle")
                    .font(.footnote)
                    .foregroundStyle(.red)
            } else {
                blockBody
            }
        }
        .unaCard()
    }

    @ViewBuilder
    private var blockBody: some View {
        switch block.kind {
        case .known(.layoutForm):
            if let form = try? block.data?.decode(FormSpec.self) {
                UNAFormView(spec: form, onSubmit: onSubmitForm)
            } else {
                Text("Form schema unavailable.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        case .known(.layoutText):
            Text(block.data?.displayString ?? "")
                .font(.body)
        case .known, .unknown:
            VStack(alignment: .leading, spacing: UnaMetrics.space2) {
                Text(block.kind.rawValue)
                    .font(.caption.monospaced())
                    .padding(.horizontal, UnaMetrics.space2)
                    .padding(.vertical, UnaMetrics.space1)
                    .background(Color.secondary.opacity(0.12))
                    .clipShape(Capsule())
                if let data = block.data, !data.displayString.isEmpty {
                    Text(data.displayString)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
            }
        }
    }
}

/// Universal server-driven form renderer for `FormSpec`.
public struct UNAFormView: View {
    public let spec: FormSpec
    public let onSubmit: (FormSpec, [String: JSONValue]) async throws -> Void

    @State private var textValues: [String: String] = [:]
    @State private var boolValues: [String: Bool] = [:]
    @State private var isSubmitting = false
    @State private var statusMessage: String?
    @State private var isError = false

    public init(
        spec: FormSpec,
        onSubmit: @escaping (FormSpec, [String: JSONValue]) async throws -> Void
    ) {
        self.spec = spec
        self.onSubmit = onSubmit
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: UnaMetrics.space3) {
            ForEach(spec.fields.filter { $0.widget != .known(.hidden) }) { field in
                fieldControl(field)
            }

            if let statusMessage {
                Text(statusMessage)
                    .font(.footnote)
                    .foregroundStyle(isError ? .red : .green)
            }

            Button {
                Task { await submit() }
            } label: {
                HStack {
                    if isSubmitting {
                        ProgressView().controlSize(.small)
                    }
                    Text(submitLabel)
                        .fontWeight(.semibold)
                }
                .frame(maxWidth: .infinity, minHeight: UnaMetrics.controlRegular)
            }
            .buttonStyle(.borderedProminent)
            .disabled(!spec.allowed || isSubmitting)
        }
    }

    private var submitLabel: String {
        switch spec.name {
        case "identity.login":
            return "Sign in"
        case "identity.register":
            return "Create account"
        default:
            return "Submit"
        }
    }

    @ViewBuilder
    private func fieldControl(_ field: FormField) -> some View {
        VStack(alignment: .leading, spacing: UnaMetrics.space1) {
            Text(field.displayLabel)
                .font(.caption.weight(.medium))
                .foregroundStyle(.secondary)

            switch field.widget {
            case .known(.password):
                SecureField(field.displayLabel, text: binding(for: field.field))
                    .textFieldStyle(.roundedBorder)
                    .frame(minHeight: UnaMetrics.controlRegular)
            case .known(.email):
                TextField(field.displayLabel, text: binding(for: field.field))
                    #if os(iOS)
                    .keyboardType(.emailAddress)
                    .textInputAutocapitalization(.never)
                    #endif
                    .autocorrectionDisabled()
                    .textFieldStyle(.roundedBorder)
                    .frame(minHeight: UnaMetrics.controlRegular)
            case .known(.checkbox):
                Toggle(field.displayLabel, isOn: boolBinding(for: field.field))
                    .labelsHidden()
                    .frame(minHeight: UnaMetrics.controlRegular, alignment: .leading)
            case .known(.textarea), .known(.richText):
                TextField(field.displayLabel, text: binding(for: field.field), axis: .vertical)
                    .lineLimit(3...6)
                    .textFieldStyle(.roundedBorder)
            case .known(.select):
                if let options = field.options, !options.isEmpty {
                    Picker(field.displayLabel, selection: binding(for: field.field)) {
                        ForEach(options) { opt in
                            Text(opt.displayLabel).tag(opt.value)
                        }
                    }
                    .pickerStyle(.menu)
                    .frame(minHeight: UnaMetrics.controlRegular, alignment: .leading)
                } else {
                    TextField(field.displayLabel, text: binding(for: field.field))
                        .textFieldStyle(.roundedBorder)
                }
            default:
                TextField(field.displayLabel, text: binding(for: field.field))
                    .textFieldStyle(.roundedBorder)
                    .frame(minHeight: UnaMetrics.controlRegular)
            }
        }
    }

    private func binding(for key: String) -> Binding<String> {
        Binding(
            get: { textValues[key] ?? "" },
            set: { textValues[key] = $0 }
        )
    }

    private func boolBinding(for key: String) -> Binding<Bool> {
        Binding(
            get: { boolValues[key] ?? false },
            set: { boolValues[key] = $0 }
        )
    }

    private func submit() async {
        isSubmitting = true
        statusMessage = nil
        isError = false
        defer { isSubmitting = false }

        var payload: [String: JSONValue] = [:]
        for field in spec.fields {
            if field.widget == .known(.hidden) {
                if field.field == "client" {
                    payload[field.field] = .string("native")
                }
                continue
            }
            if field.widget == .known(.checkbox) {
                payload[field.field] = .bool(boolValues[field.field] ?? false)
            } else {
                payload[field.field] = .string(textValues[field.field] ?? "")
            }
        }

        do {
            try await onSubmit(spec, payload)
            statusMessage = "Submitted successfully."
        } catch {
            isError = true
            statusMessage = error.localizedDescription
        }
    }
}
#endif
