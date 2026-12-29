package tubcal

import android.app.Application
import coil3.ImageLoader
import coil3.SingletonImageLoader
import coil3.disk.DiskCache
import coil3.disk.directory
import coil3.gif.AnimatedImageDecoder
import coil3.memory.MemoryCache
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import tubcal.core.Background
import tubcal.core.Core
import tubcal.core.Modules
import tubcal.core.Net

class TubcalApp : Application(), SingletonImageLoader.Factory {
    override fun onCreate() {
        super.onCreate()
        Core.init(this)
        // the one that only starts Tubcal again needs none of this
        if (getProcessName().endsWith(":again")) return
        Modules.init()
        Background.arrange()
    }

    override fun newImageLoader(context: android.content.Context): ImageLoader = ImageLoader.Builder(context)
        .components {
            Modules.all.forEach { it.pictures(this) }
            add(Net.Asking)
            add(OkHttpNetworkFetcherFactory(callFactory = { Net.http }))
            add(AnimatedImageDecoder.Factory())
        }
        .memoryCache { MemoryCache.Builder().maxSizePercent(context, 0.22).build() }
        .diskCache { DiskCache.Builder().directory(cacheDir.resolve("pictures")).maxSizeBytes(200L * 1024 * 1024).build() }
        .build()
}
