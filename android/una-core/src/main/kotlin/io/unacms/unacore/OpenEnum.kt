package io.unacms.unacore

import kotlinx.serialization.KSerializer
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull

/**
 * Wire-tolerant open string value.
 *
 * Server enums in `una-rs` are extensible across releases and custom modules.
 * Decoding an unknown string never throws `SerializationException`; instead it
 * preserves the exact server string inside [Unknown] so older Android builds
 * keep working and round-trip unknown values losslessly.
 */
interface OpenStringRaw {
    val wireValue: String
}

sealed class OpenEnum<K : OpenStringRaw> {
    data class Known<K : OpenStringRaw>(val value: K) : OpenEnum<K>()
    data class Unknown<K : OpenStringRaw>(val raw: String) : OpenEnum<K>()

    val rawValue: String
        get() = when (this) {
            is Known -> value.wireValue
            is Unknown -> raw
        }

    val knownValue: K?
        get() = (this as? Known)?.value

    val isUnknown: Boolean
        get() = this is Unknown

    override fun toString(): String = rawValue

    companion object {
        fun <K : OpenStringRaw> parse(raw: String, knownValues: Iterable<K>): OpenEnum<K> {
            val match = knownValues.firstOrNull { it.wireValue == raw }
            return if (match != null) Known(match) else Unknown(raw)
        }
    }
}

open class OpenEnumSerializer<K : OpenStringRaw>(
    serialName: String,
    private val knownValues: List<K>,
) : KSerializer<OpenEnum<K>> {
    override val descriptor: SerialDescriptor =
        PrimitiveSerialDescriptor(serialName, PrimitiveKind.STRING)

    override fun serialize(encoder: Encoder, value: OpenEnum<K>) {
        encoder.encodeString(value.rawValue)
    }

    override fun deserialize(decoder: Decoder): OpenEnum<K> {
        return OpenEnum.parse(decoder.decodeString(), knownValues)
    }
}

val UnaJson: Json = Json {
    ignoreUnknownKeys = true
    encodeDefaults = true
    explicitNulls = true
    isLenient = false
}

fun JsonElement.displayString(): String = when (this) {
    is JsonNull -> ""
    is JsonPrimitive -> {
        if (isString) content
        else booleanOrNull?.let { if (it) "Yes" else "No" }
            ?: longOrNull?.toString()
            ?: doubleOrNull?.toString()
            ?: contentOrNull
            ?: ""
    }
    is JsonArray -> joinToString(", ") { it.displayString() }
    is JsonObject -> if (size == 1) "1 field" else "$size fields"
}
