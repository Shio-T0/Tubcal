plugins { id("tubcal.module") }

// a leaf for each month: the ink, and the one red thing in it
tubcal { assets.addAll((1..12).flatMap { n -> listOf("ink", "red").map { "desktop/modules/calendar/ui/art/m%02d-$it.png".format(n) } }) }
