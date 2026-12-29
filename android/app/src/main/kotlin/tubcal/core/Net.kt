package tubcal.core

import coil3.Extras
import coil3.intercept.Interceptor
import coil3.network.httpHeaders
import java.io.File
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.serialization.json.JsonElement
import okhttp3.Call
import okhttp3.Callback
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

/** Which page a picture is on, for the sites that want to know. */
val Referer = Extras.Key<String?>(null)

object Net {
    /** One way out for everything. It keeps no cookies. */
    val http: OkHttpClient by lazy {
        OkHttpClient.Builder().connectTimeout(12, TimeUnit.SECONDS).readTimeout(25, TimeUnit.SECONDS).callTimeout(0, TimeUnit.SECONDS).build()
    }

    const val BROWSER = "Mozilla/5.0 (Android 15; Mobile; rv:140.0) Gecko/140.0 Firefox/140.0"
    val AGENT = "Tubcal/${tubcal.BuildConfig.VERSION_NAME} (Android; +https://github.com/Shio-T0/Tubcal)"

    suspend fun call(r: Request): Response = suspendCancellableCoroutine { go ->
        val call = http.newCall(r)
        go.invokeOnCancellation { call.cancel() }
        call.enqueue(object : Callback {
            override fun onFailure(call: Call, e: IOException) = go.resumeWithException(e)
            override fun onResponse(call: Call, response: Response) = go.resume(response)
        })
    }

    suspend fun text(url: String, agent: String = AGENT, max: Long = 16_000_000): String = io {
        call(Request.Builder().url(url).header("User-Agent", agent).build()).use { r ->
            if (!r.isSuccessful) throw Trouble("${Fmt.host(url)} answered ${r.code}.")
            r.peekBody(max).string()
        }
    }

    suspend fun json(url: String): JsonElement = parse(text(url))

    /** To a file, saying how far it is. */
    suspend fun download(url: String, to: File, told: (Long, Long) -> Unit = { _, _ -> }) = io {
        call(Request.Builder().url(url).header("User-Agent", AGENT).build()).use { r ->
            if (!r.isSuccessful) throw Trouble("${Fmt.host(url)} answered ${r.code}.")
            val whole = r.body.contentLength()
            to.parentFile?.mkdirs()
            to.outputStream().use { out ->
                r.body.byteStream().use { from ->
                    val buf = ByteArray(1 shl 16)
                    var n = 0L
                    while (true) {
                        val k = from.read(buf)
                        if (k < 0) break
                        kotlinx.coroutines.currentCoroutineContext().let { if (it[kotlinx.coroutines.Job]?.isActive == false) throw kotlinx.coroutines.CancellationException() }
                        out.write(buf, 0, k)
                        n += k
                        told(n, whole)
                    }
                }
            }
        }
    }

    /** Pictures say who asks, and which page they're on when a site wants that. */
    object Asking : Interceptor {
        override suspend fun intercept(chain: Interceptor.Chain): coil3.request.ImageResult {
            val r = chain.request
            val url = r.data as? String ?: return chain.proceed()
            val headers = coil3.network.NetworkHeaders.Builder().set("User-Agent", if ("wikimedia.org" in url) AGENT else BROWSER)
            r.extras[Referer]?.let { headers["Referer"] = it }
            return chain.withRequest(r.newBuilder().httpHeaders(headers.build()).build()).proceed()
        }
    }
}
