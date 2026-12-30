// Pictures that only the Rust half can get: a source's covers and pages, by an address of
// the room's own (`sumi:…`).
package tubcal.read

import coil3.ComponentRegistry
import coil3.ImageLoader
import coil3.decode.DataSource
import coil3.decode.ImageSource
import coil3.fetch.FetchResult
import coil3.fetch.Fetcher
import coil3.fetch.SourceFetchResult
import coil3.key.Keyer
import coil3.map.Mapper
import coil3.request.Options
import java.io.File
import kotlinx.coroutines.launch
import okio.Path.Companion.toPath
import tubcal.core.Core
import tubcal.ui.Shot
import tubcal.ui.Viewer

private data class Art(val url: String)

private class Fetched(private val url: String, private val o: Options) : Fetcher {
    override suspend fun fetch(): FetchResult = SourceFetchResult(ImageSource(Pictures.file(url).toPath(), o.fileSystem), null, DataSource.DISK)

    object Factory : Fetcher.Factory<Art> {
        override fun create(data: Art, options: Options, imageLoader: ImageLoader): Fetcher = Fetched(data.url, options)
    }

    object Key : Keyer<Art> {
        override fun key(data: Art, options: Options) = data.url
    }

    /** Any picture asked for by such an address is one of these, whichever page asks. */
    object Named : Mapper<String, Art> {
        override fun map(data: String, options: Options) = if (data.startsWith("sumi:")) Art(data) else null
    }
}

internal fun ComponentRegistry.Builder.covers() = add(Fetched.Named).add(Fetched.Factory).add(Fetched.Key)

/** A cover over the whole window; a source's as the file it's kept in. */
internal fun viewCover(url: String, title: String) {
    if (!url.startsWith("sumi:")) return Viewer.show(url, title)
    Core.scope.launch { Viewer.show(listOf(Shot(File(Pictures.file(url)), title, name = title))) }
}
