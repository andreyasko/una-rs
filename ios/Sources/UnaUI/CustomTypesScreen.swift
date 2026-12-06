#if canImport(SwiftUI)
import SwiftUI
import UnaCore

public struct CustomTypesScreen: View {
    public let session: AppSessionModel

    public init(session: AppSessionModel) {
        self.session = session
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: UnaMetrics.space3) {
                if session.config.types.isEmpty {
                    ContentUnavailableView {
                        Label("No custom types enabled", systemImage: "square.stack.3d.up")
                    } description: {
                        Text(session.lastError ?? "Publish a custom type or install an App Pack in Studio, then refresh.")
                    } actions: {
                        Button("Refresh") {
                            Task { await session.forceHotModeRefresh() }
                        }
                        .buttonStyle(.borderedProminent)
                        .frame(minHeight: UnaMetrics.controlRegular)
                    }
                    .padding(.top, UnaMetrics.space8)
                } else {
                    ForEach(session.config.types) { typeInfo in
                        NavigationLink {
                            CustomTypeDetailView(typeSummary: typeInfo, session: session)
                        } label: {
                            HStack(spacing: UnaMetrics.space3) {
                                ZStack {
                                    RoundedRectangle(cornerRadius: UnaMetrics.radiusSmall, style: .continuous)
                                        .fill(Color.accentColor.opacity(0.14))
                                    Image(systemName: UnaIcons.sfSymbol(for: typeInfo.icon))
                                        .foregroundStyle(.tint)
                                }
                                .frame(width: UnaMetrics.avatarLG, height: UnaMetrics.avatarLG)

                                VStack(alignment: .leading, spacing: 2) {
                                    Text(typeInfo.localizedPlural())
                                        .font(.headline)
                                        .foregroundStyle(.primary)
                                    Text("\(typeInfo.typeKey) · v\(typeInfo.version) · \(typeInfo.fieldCount) fields")
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }

                                Spacer(minLength: 0)
                                Image(systemName: "chevron.right")
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(.tertiary)
                            }
                            .unaCard()
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            .padding(UnaMetrics.space4)
        }
        .background(Color.unaCanvas)
        .refreshable {
            await session.forceHotModeRefresh()
        }
    }
}

public struct CustomTypeDetailView: View {
    public let typeSummary: ClientTypeInfo
    public let session: AppSessionModel

    @State private var schema: PublicTypeInfo?
    @State private var items: [TypeItemView] = []
    @State private var isLoading = true
    @State private var errorMessage: String?
    @State private var showComposer = false

    public init(typeSummary: ClientTypeInfo, session: AppSessionModel) {
        self.typeSummary = typeSummary
        self.session = session
    }

    public var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: UnaMetrics.space3) {
                if let description = schema?.descriptionEn, !description.isEmpty {
                    Text(description)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }

                if let errorMessage {
                    Label(errorMessage, systemImage: "exclamationmark.triangle")
                        .font(.footnote)
                        .foregroundStyle(.red)
                        .unaCard()
                }

                if isLoading && items.isEmpty {
                    ProgressView()
                        .frame(maxWidth: .infinity)
                        .padding(.top, UnaMetrics.space8)
                } else if items.isEmpty {
                    ContentUnavailableView(
                        "No \(typeSummary.localizedPlural().lowercased()) yet",
                        systemImage: UnaIcons.sfSymbol(for: typeSummary.icon),
                        description: Text("Tap + to publish the first \(typeSummary.localizedLabel().lowercased()).")
                    )
                    .padding(.top, UnaMetrics.space6)
                } else {
                    ForEach(items) { item in
                        VStack(alignment: .leading, spacing: UnaMetrics.space2) {
                            Text(item.title)
                                .font(.headline)
                            if let body = item.body, !body.isEmpty {
                                Text(body)
                                    .font(.subheadline)
                                    .foregroundStyle(.secondary)
                            }
                            if !item.fields.isEmpty {
                                FlowFieldChips(fields: item.fields)
                            }
                        }
                        .unaCard()
                    }
                }
            }
            .padding(UnaMetrics.space4)
        }
        .background(Color.unaCanvas)
        .navigationTitle(typeSummary.localizedPlural())
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button {
                    showComposer = true
                } label: {
                    Label("New \(typeSummary.localizedLabel())", systemImage: "plus")
                }
                .disabled(schema == nil)
            }
        }
        .sheet(isPresented: $showComposer) {
            if let schema {
                TypeItemComposerSheet(schema: schema, session: session) { created in
                    items.insert(created, at: 0)
                }
            }
        }
        .task {
            await load()
        }
        .refreshable {
            await load()
        }
    }

    private func load() async {
        isLoading = true
        errorMessage = nil
        defer { isLoading = false }
        do {
            async let schemaTask = session.fetchPublicType(key: typeSummary.typeKey)
            async let itemsTask = session.fetchTypeItems(key: typeSummary.typeKey)
            self.schema = try await schemaTask
            self.items = try await itemsTask
        } catch {
            self.errorMessage = error.localizedDescription
        }
    }
}

private struct FlowFieldChips: View {
    let fields: [String: JSONValue]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: UnaMetrics.space2) {
                ForEach(fields.keys.sorted(), id: \.self) { key in
                    if let val = fields[key], !val.displayString.isEmpty {
                        Text("\(key): \(val.displayString)")
                            .font(.caption.weight(.medium))
                            .padding(.horizontal, UnaMetrics.space2)
                            .padding(.vertical, UnaMetrics.space1)
                            .background(Color.accentColor.opacity(0.12))
                            .clipShape(Capsule())
                    }
                }
            }
        }
    }
}

private struct TypeItemComposerSheet: View {
    let schema: PublicTypeInfo
    let session: AppSessionModel
    let onCreated: (TypeItemView) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var title = ""
    @State private var bodyText = ""
    @State private var fieldInputs: [String: String] = [:]
    @State private var isSaving = false
    @State private var errorMessage: String?

    var body: some View {
        NavigationStack {
            Form {
                Section("Entry") {
                    TextField("Title", text: $title)
                    TextField("Details", text: $bodyText, axis: .vertical)
                        .lineLimit(3...6)
                }

                if !schema.fields.isEmpty {
                    Section("Fields") {
                        ForEach(schema.fields) { field in
                            TextField(
                                field.required ? "\(field.labelEn) *" : field.labelEn,
                                text: Binding(
                                    get: { fieldInputs[field.name] ?? "" },
                                    set: { fieldInputs[field.name] = $0 }
                                )
                            )
                        }
                    }
                }

                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .foregroundStyle(.red)
                            .font(.footnote)
                    }
                }
            }
            .navigationTitle("New \(schema.labelEn)")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Publish") {
                        Task { await publish() }
                    }
                    .disabled(title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || isSaving)
                }
            }
        }
    }

    private func publish() async {
        isSaving = true
        errorMessage = nil
        defer { isSaving = false }

        var fields: [String: JSONValue] = [:]
        for field in schema.fields {
            let raw = (fieldInputs[field.name] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if raw.isEmpty { continue }
            switch field.kind {
            case .known(.number):
                if let intVal = Int64(raw) {
                    fields[field.name] = .integer(intVal)
                } else if let dblVal = Double(raw) {
                    fields[field.name] = .double(dblVal)
                } else {
                    fields[field.name] = .string(raw)
                }
            case .known(.boolean):
                fields[field.name] = .bool(raw.lowercased() == "true" || raw == "1" || raw.lowercased() == "yes")
            default:
                fields[field.name] = .string(raw)
            }
        }

        let trimmedBody = bodyText.trimmingCharacters(in: .whitespacesAndNewlines)
        let req = CreateTypeItemRequest(
            title: title.trimmingCharacters(in: .whitespacesAndNewlines),
            body: trimmedBody.isEmpty ? nil : trimmedBody,
            fields: fields
        )

        do {
            let created = try await session.createTypeItem(key: schema.typeKey, request: req)
            onCreated(created)
            dismiss()
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
#endif
