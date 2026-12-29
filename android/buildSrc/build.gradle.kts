plugins { `kotlin-dsl` }

fun plugin(p: Provider<PluginDependency>) = p.map { "${it.pluginId}:${it.pluginId}.gradle.plugin:${it.version}" }

dependencies {
    implementation(plugin(libs.plugins.app))
    implementation(plugin(libs.plugins.compose))
    implementation(plugin(libs.plugins.serialization))
    implementation(libs.kotlin.gradle)
}
