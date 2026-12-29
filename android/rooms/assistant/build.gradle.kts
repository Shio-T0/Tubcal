plugins { id("tubcal.module") }

tubcal {
    assets.addAll(listOf("src/ring.frag", "ui/art/strokes.png").map { "desktop/modules/assistant/$it" })
}
