// Reading JSON without ceremony, as the desktop's `Get` does: a missing or strange
// field is an empty one.
package tubcal.core

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.put

val Loose = Json { ignoreUnknownKeys = true; isLenient = true; coerceInputValues = true; explicitNulls = false; encodeDefaults = true }

private val none = JsonObject(emptyMap())
private val nothing = JsonArray(emptyList())

fun JsonElement?.at(k: String): JsonElement = (this as? JsonObject)?.get(k) ?: JsonNull
fun JsonElement?.obj(k: String): JsonObject = at(k) as? JsonObject ?: none
fun JsonElement?.list(k: String): JsonArray = at(k) as? JsonArray ?: nothing
fun JsonElement?.s(k: String): String = at(k).text()
fun JsonElement?.text(): String = (this as? JsonPrimitive)?.contentOrNull ?: ""
fun JsonElement?.f(k: String): Double? = s(k).toDoubleOrNull()
fun JsonElement?.i(k: String): Long? = s(k).let { it.toLongOrNull() ?: it.toDoubleOrNull()?.toLong() }
fun JsonElement?.int(k: String): Int = i(k)?.toInt() ?: 0
fun JsonElement?.b(k: String): Boolean = s(k) == "true"
fun JsonElement?.has(k: String): Boolean = at(k) !is JsonNull
val JsonElement?.asObj: JsonObject get() = this as? JsonObject ?: none
val JsonElement?.asList: JsonArray get() = this as? JsonArray ?: nothing
fun JsonArray.objs(): List<JsonObject> = filterIsInstance<JsonObject>()
fun JsonArray.texts(): List<String> = map { it.text() }.filter { it.isNotEmpty() }

fun parse(s: String): JsonElement = runCatching { Loose.parseToJsonElement(s) }.getOrDefault(JsonNull)

/** Read as a T, and never on the main thread: some hundred rows take longer than a frame. */
suspend inline fun <reified T> JsonElement.to(): T = withContext(Dispatchers.Default) { Loose.decodeFromJsonElement<T>(this@to) }

fun of(vararg p: Pair<String, Any?>): JsonObject = buildJsonObject { p.forEach { (k, v) -> set(k, v) } }

fun JsonObjectBuilder.set(k: String, v: Any?) {
    put(k, json(v))
}

fun json(v: Any?): JsonElement = when (v) {
    null -> JsonNull
    is JsonElement -> v
    is String -> JsonPrimitive(v)
    is Number -> JsonPrimitive(v)
    is Boolean -> JsonPrimitive(v)
    is Iterable<*> -> JsonArray(v.map(::json))
    is Map<*, *> -> JsonObject(v.entries.associate { it.key.toString() to json(it.value) })
    else -> JsonPrimitive(v.toString())
}

/** The same object, with some fields changed or added. A null takes a field out. */
fun JsonObject.with(vararg p: Pair<String, Any?>): JsonObject {
    val m = toMutableMap()
    p.forEach { (k, v) -> if (v == null) m.remove(k) else m[k] = json(v) }
    return JsonObject(m)
}
