plugins { id("tubcal.module") }

dependencies {
    implementation(project(":player"))
    implementation(libs.newpipe)
}
