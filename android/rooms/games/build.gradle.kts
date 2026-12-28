plugins { id("tubcal.module") }

tubcal {
    assets.addAll(
        listOf("src/garden.frag", "ui/art/chess.png", "ui/art/wood.png", "ui/art/leaves.png", "ui/art/stone-1.png", "ui/art/stone-2.png", "ui/art/stone-3.png").map { "desktop/modules/games/$it" },
    )
}
