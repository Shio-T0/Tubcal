plugins { id("tubcal.module") }

tubcal { assets.add("desktop/modules/podcasts/src/podcasts/sea.frag") }

dependencies { implementation(project(":player")) }
