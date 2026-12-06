import Foundation

/// A wire-tolerant open string value.
///
/// Server enums in `una-rs` are extensible across releases and custom modules.
/// Decoding an unknown string never throws `DecodingError`; instead it preserves
/// the exact server string inside `.unknown(String)` so older native builds keep
/// working and round-trip unknown values losslessly.
public protocol OpenStringRaw: Hashable, Sendable, RawRepresentable where RawValue == String {}

public enum OpenEnum<Known: OpenStringRaw>: Hashable, Sendable, Codable, CustomStringConvertible {
    case known(Known)
    case unknown(String)

    public init(rawValue: String) {
        if let value = Known(rawValue: rawValue) {
            self = .known(value)
        } else {
            self = .unknown(rawValue)
        }
    }

    public var rawValue: String {
        switch self {
        case .known(let value):
            return value.rawValue
        case .unknown(let raw):
            return raw
        }
    }

    public var knownValue: Known? {
        if case .known(let value) = self {
            return value
        }
        return nil
    }

    public var isUnknown: Bool {
        if case .unknown = self {
            return true
        }
        return false
    }

    public var description: String { rawValue }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        let raw = try container.decode(String.self)
        self.init(rawValue: raw)
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

/// Type-erased, `Sendable` JSON value for dynamic server payloads such as
/// block data, runtime type fields, and form values.
public enum JSONValue: Hashable, Sendable, Codable {
    case null
    case bool(Bool)
    case integer(Int64)
    case double(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    public init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        if container.decodeNil() {
            self = .null
        } else if let bool = try? container.decode(Bool.self) {
            self = .bool(bool)
        } else if let int = try? container.decode(Int64.self) {
            self = .integer(int)
        } else if let double = try? container.decode(Double.self) {
            self = .double(double)
        } else if let string = try? container.decode(String.self) {
            self = .string(string)
        } else if let array = try? container.decode([JSONValue].self) {
            self = .array(array)
        } else if let object = try? container.decode([String: JSONValue].self) {
            self = .object(object)
        } else {
            throw DecodingError.dataCorruptedError(
                in: container,
                debugDescription: "Unsupported JSON value"
            )
        }
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .null:
            try container.encodeNil()
        case .bool(let value):
            try container.encode(value)
        case .integer(let value):
            try container.encode(value)
        case .double(let value):
            try container.encode(value)
        case .string(let value):
            try container.encode(value)
        case .array(let value):
            try container.encode(value)
        case .object(let value):
            try container.encode(value)
        }
    }

    public var stringValue: String? {
        if case .string(let value) = self { return value }
        return nil
    }

    public var intValue: Int64? {
        if case .integer(let value) = self { return value }
        return nil
    }

    public var doubleValue: Double? {
        switch self {
        case .double(let value): return value
        case .integer(let value): return Double(value)
        default: return nil
        }
    }

    public var boolValue: Bool? {
        if case .bool(let value) = self { return value }
        return nil
    }

    public var objectValue: [String: JSONValue]? {
        if case .object(let value) = self { return value }
        return nil
    }

    public var arrayValue: [JSONValue]? {
        if case .array(let value) = self { return value }
        return nil
    }

    public var displayString: String {
        switch self {
        case .null: return ""
        case .bool(let value): return value ? "Yes" : "No"
        case .integer(let value): return String(value)
        case .double(let value): return String(value)
        case .string(let value): return value
        case .array(let items): return items.map(\.displayString).joined(separator: ", ")
        case .object(let map): return map.count == 1 ? "1 field" : "\(map.count) fields"
        }
    }

    /// Decode a strongly-typed model from this dynamic JSON value.
    public func decode<T: Decodable>(_ type: T.Type, using decoder: JSONDecoder = .una) throws -> T {
        let data = try JSONEncoder.una.encode(self)
        return try decoder.decode(T.self, from: data)
    }
}

public extension JSONDecoder {
    static var una: JSONDecoder {
        let decoder = JSONDecoder()
        return decoder
    }
}

public extension JSONEncoder {
    static var una: JSONEncoder {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return encoder
    }
}
