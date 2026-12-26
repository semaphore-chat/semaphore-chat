// Generated from semaphore-core's model/themes.rs. Don't edit: change the themes, then run
// `SEMAPHORE_WRITE_WORDS=1 cargo test -p semaphore-core --test shared_words`.
package app.semaphorechat.android.kit.stories

/** A named theme: its roles as `#rrggbbaa` in [app.semaphorechat.android.kit.KitPalette]'s order. */
class StoryNamedTheme(val id: String, val name: String, val line: String, val roles: String)

object StoryNamedThemes {
    val dark: List<StoryNamedTheme> = listOf(
        StoryNamedTheme(
            "midnight",
            "Midnight",
            "Navy rooms with one warm lamp on.",
            "070e1cff 0e182fff 182543ff 263962ff f1f2f5ff a5aab4ff 868b96ff ffb547ff 111214ff ffb547ff " +
                "ffb547ff 3ddc84ff ffb84dff ff6b7dff 111214ff 111214ff 06091199 070e1cff 070e1cff 0e182fff",
        ),
        StoryNamedTheme(
            "blue-hour",
            "Blue Hour",
            "Sky blue on dusk blue, soft all the way through.",
            "101c2eff 1b2b46ff 273b5aff 395075ff f1f2f5ff a6acb5ff 8b929cff 5cb8ffff 111214ff 9ad1ffff " +
                "5cb8ffff 3ddc84ff ffb84dff ff7a88ff 111214ff 111214ff 060a1199 101c2eff 101c2eff 1b2b46ff",
        ),
        StoryNamedTheme(
            "lights-out",
            "Lights Out",
            "True black and silver. No color at all.",
            "000000ff 111111ff 1f1f1fff 333333ff f2f2f2ff aaaaaaff 8b8b8bff e8e8e8ff 121212ff e8e8e8ff " +
                "e8e8e8ff 3ddc84ff ffb84dff ff6b7dff 121212ff 121212ff 09090999 000000ff 000000ff 111111ff",
        ),
        StoryNamedTheme(
            "glow-stick",
            "Glow Stick",
            "True black with an acid green that means it.",
            "000000ff 0f120fff 1c211cff 2d352eff f1f3f1ff a5ada6ff 858e86ff 7dff3aff 111311ff 7dff3aff " +
                "7dff3aff 3ddc84ff ffb84dff ff6b7dff 111311ff 111311ff 060b0699 000000ff 000000ff 0f120fff",
        ),
        StoryNamedTheme(
            "ember",
            "Ember",
            "Charcoal with a fire still going behind it.",
            "151110ff 211917ff 2f2420ff 49362fff f5f2f1ff b2a7a4ff 948884ff ff7a2fff 141211ff ff945fff " +
                "ff7a2fff 3ddc84ff ffb84dff ff6b7dff 141211ff 141211ff 0f070599 7a2410ff 1a0a06ff 211917ff",
        ),
        StoryNamedTheme(
            "cherry-cola",
            "Cherry Cola",
            "Dark, sweet and very red.",
            "1b0809ff 2d0e11ff 40181cff 5e262cff f5f1f1ff b3a7a7ff 958788ff ff4d5eff 141212ff fe8e8fff " +
                "ff4d5eff 3ddc84ff ffb84dff ff6b7dff 141212ff 141212ff 10070799 1b0809ff 1b0809ff 2d0e11ff",
        ),
        StoryNamedTheme(
            "espresso",
            "Espresso",
            "Brown leather, milk foam.",
            "241912ff 37281dff 48362bff 604b3dff f4f2f1ff b7b1adff 97908cff e9c9a0ff 131211ff e9c9a0ff " +
                "e9c9a0ff 3ddc84ff ffb84dff fe7987ff 131211ff 131211ff 0d080699 241912ff 241912ff 37281dff",
        ),
        StoryNamedTheme(
            "pine",
            "Pine",
            "Deep woods with a cabin window lit.",
            "08110aff 0f1d12ff 192b1dff 28422dff f1f3f1ff a6aca7ff 868d87ff f2d16bff 111312ff f2d16bff " +
                "f2d16bff 3ddc84ff ffb84dff ff6b7dff 111312ff 111312ff 060b0799 08110aff 08110aff 0f1d12ff",
        ),
        StoryNamedTheme(
            "deep-sea",
            "Deep Sea",
            "Teal going down to navy, coral on the way.",
            "051014ff 091c23ff 112a33ff 1d404cff f1f3f3ff a5abaeff 868c8fff ff8a70ff 111213ff ff947cff " +
                "ff9b84ff 3ddc84ff ffb84dff ff6b7dff 111213ff 111213ff 060a0c99 0f6b7aff 0a1a3aff 091c23ff",
        ),
        StoryNamedTheme(
            "northern-lights",
            "Northern Lights",
            "Green into violet around a quiet night.",
            "111214ff 191c20ff 23272dff 353c45ff f2f2f3ff a8aaaeff 898b8fff 5ef2b8ff 121213ff 5ef2b8ff " +
                "5ef2b8ff 3ddc84ff ffb84dff ff6b7dff 121213ff 121213ff 080a0c99 01764fff 4b2a9aff 191c20ff",
        ),
        StoryNamedTheme(
            "last-call",
            "Last Call",
            "Orange sky, plum shadows, nobody going home.",
            "161012ff 24181aff 332125ff 4f3138ff f5f1f2ff b2a7a9ff 94888aff ff9f6eff 141212ff ff9f6eff " +
                "ff9f6eff 3ddc84ff ffb84dff ff6b7dff 141212ff 141212ff 0f070999 a63b11ff 5b1a6eff 24181aff",
        ),
        StoryNamedTheme(
            "arcade",
            "Arcade",
            "Hot pink on indigo, coins on the glass.",
            "0b0d1cff 14172fff 202342ff 313661ff f2f2f5ff a7a9b4ff 888a96ff ff4fb8ff 121214ff fe88c7ff " +
                "ff7ac3ff 3ddc84ff ffb84dff ff6b7dff 121214ff 121214ff 08091199 a3147aff 1b3fb8ff 14172fff",
        ),
        StoryNamedTheme(
            "graphite",
            "Graphite",
            "Plain mid gray and blue. The easy one.",
            "1c1d1fff 2a2b2dff 37393bff 4b4d51ff f2f2f3ff a9aaacff 909294ff 6aa5ffff 121213ff a6caffff " +
                "6aa5ffff 3ddc84ff ffb84dff fe7886ff 121213ff 121213ff 090a0b99 1c1d1fff 1c1d1fff 2a2b2dff",
        ),
        StoryNamedTheme(
            "thunder",
            "Thunder",
            "Storm-cloud blue-gray, one yellow strike.",
            "141c27ff 202c3cff 2d3c4dff 405166ff f2f2f3ff b3b5b8ff 909295ff ffe14aff 121213ff ffe14aff " +
                "ffe14aff 3ddc84ff ffb84dff ff7b89ff 121213ff 121213ff 080a0c99 141c27ff 141c27ff 202c3cff",
        ),
        StoryNamedTheme(
            "old-penny",
            "Old Penny",
            "Weathered green copper with the shine rubbed back.",
            "0f1f1dff 19302eff 26403dff 375753ff f1f3f2ff a6acabff 8d9493ff f09a62ff 111212ff ffbe96ff " +
                "f09a62ff 3ddc84ff ffb84dff ff7c8aff 111212ff 111212ff 060b0a99 0f1f1dff 0f1f1dff 19302eff",
        ),
        StoryNamedTheme(
            "swamp",
            "Swamp",
            "Olive and lime. Home for frogs.",
            "191e0bff 282f13ff 363f1fff 4a552fff f2f3f0ff b5b8b0ff 91948bff c3e84aff 121211ff c3e84aff " +
                "c3e84aff 3ddc84ff ffb84dff ff7c8aff 121211ff 121211ff 090a0599 191e0bff 191e0bff 282f13ff",
        ),
        StoryNamedTheme(
            "grape-soda",
            "Grape Soda",
            "The purple one, if you want purple.",
            "1d1436ff 2e2151ff 3d2f67ff 534285ff f2f2f5ff abaab5ff 918f9bff d3a4ffff 121214ff dcb9ffff " +
                "d3a4ffff 3ddc84ff ffb84dff ff7584ff 121214ff 121214ff 0a081099 1d1436ff 1d1436ff 2e2151ff",
        ),
        StoryNamedTheme(
            "chalkboard",
            "Chalkboard",
            "High contrast: white and yellow on black, with outlines. High contrast.",
            "000000ff 111111ff 1f1f1fff 696969ff f2f2f2ff aaaaaaff 9e9e9eff ffe600ff 121212ff ffe600ff " +
                "ffe600ff 3ddc84ff ffb84dff ff848fff 121212ff 121212ff 09090999 000000ff 000000ff 696969ff",
        ),
    )

    val light: List<StoryNamedTheme> = listOf(
        StoryNamedTheme(
            "fresh-paint",
            "Fresh Paint",
            "White walls, clean blue. Nothing in the way.",
            "e1e8f5ff ffffffff e7effcff c3d2ebff 1c1f25ff 535861ff 636971ff 1472d8ff f9fafcff 004b96ff " +
                "1f7ae0ff 027841ff 8f5e01ff c02f4aff f9fafcff f9fafcff 11161f73 e1e8f5ff e1e8f5ff ffffffff",
        ),
        StoryNamedTheme(
            "newsprint",
            "Newsprint",
            "Warm paper with a red headline.",
            "ddd8d2ff f3f0ebff e4dfd8ff cac3b9ff 211f1dff 5a5854ff 615e5bff d0212bff fafaf9ff 8c0113ff " +
                "d0212bff 016e3bff 825601ff b52241ff fafaf9ff fafaf9ff 18161273 ddd8d2ff ddd8d2ff f3f0ebff",
        ),
        StoryNamedTheme(
            "fire-truck",
            "Fire Truck",
            "Bright red frame, white inside, sirens optional.",
            "f8edecff fffbfbff f5e3e1ff e5c9c6ff 251d1cff 615553ff 776a69ff dc2626ff fcf9f9ff 9d000cff " +
                "840109ff 027841ff 8e5e00ff c02f4aff fcf9f9ff fcf9f9ff 1e131173 f0524aff f0524aff fffbfbff",
        ),
        StoryNamedTheme(
            "lemonade",
            "Lemonade",
            "Pale yellow with a pink straw.",
            "f5dd93ff fff3d0ff f7e4a8ff e0c574ff 211f1aff 5b584fff 656259ff d6247aff fbfaf8ff 8e004cff " +
                "d6247aff 00723dff 875901ff b92745ff fbfaf8ff fbfaf8ff 19160d73 f5dd93ff f5dd93ff fff3d0ff",
        ),
        StoryNamedTheme(
            "taxi",
            "Taxi",
            "Loud yellow frame, black buttons.",
            "e8e8e8ff ffffffff eeeeeeff d1d1d1ff 1f1f1fff 585858ff 686868ff 262626ff fafafaff 262626ff " +
                "262626ff 027841ff 8f5f02ff c1304bff fafafaff fafafaff 16161673 ffc91fff ffc91fff ffffffff",
        ),
        StoryNamedTheme(
            "mint-chip",
            "Mint Chip",
            "Mint ice cream, chocolate buttons.",
            "9acbb2ff ccecdbff b2ddc6ff 8dc2a7ff 1c211eff 49514dff 49514dff 5a3420ff f9fbfaff 4f2a16ff " +
                "5a3420ff 005b30ff 6e4700ff a10032ff f9fbfaff f9fbfaff 10181473 9acbb2ff 9acbb2ff ccecdbff",
        ),
        StoryNamedTheme(
            "matcha",
            "Matcha",
            "Milky green tea. Calm.",
            "d6dccaff eef2e5ff dce3ceff bfc9abff 1e201cff 575953ff 5e605aff 3f6b1dff fafaf9ff 264d00ff " +
                "3f6b1dff 016e3bff 845600ff b62342ff fafaf9ff fafaf9ff 15171073 d6dccaff d6dccaff eef2e5ff",
        ),
        StoryNamedTheme(
            "peach",
            "Peach",
            "Ripe peach with a teal leaf.",
            "dfb39dff fadccdff efc7b4ff d8a890ff 241e1bff 544a46ff 544a46ff 017276ff fcf9f8ff 003638ff " +
                "017276ff 00582eff 694501ff 9b0130ff fcf9f8ff fcf9f8ff 1d130f73 dfb39dff dfb39dff fadccdff",
        ),
        StoryNamedTheme(
            "bubblegum",
            "Bubblegum",
            "Pink on pink on pink.",
            "eda6c1ff ffd6e5ff fcbcd4ff e799b8ff 241d20ff 53484cff 53484cff c30272ff fcf9faff 610036ff " +
                "c30272ff 00572dff 684300ff 99002fff fcf9faff fcf9faff 1d121773 eda6c1ff eda6c1ff ffd6e5ff",
        ),
        StoryNamedTheme(
            "beach-day",
            "Beach Day",
            "Blue sky down to sand.",
            "f2f0ecff fdfcfaff ebe7e2ff d7d0c7ff 211f1cff 5b5753ff 716d69ff 0a70acff fbfaf9ff 00507fff " +
                "026ba6ff 027841ff 8f5e01ff c02f4aff fbfaf9ff fbfaf9ff 19151173 6cc6f2ff f6d58eff fdfcfaff",
        ),
        StoryNamedTheme(
            "sherbet",
            "Sherbet",
            "Orange melting into raspberry.",
            "f7edeeff fffbfcff f3e3e4ff e2caccff 241d1eff 5f5556ff 756a6bff cf3328ff fcf9f9ff 9d0102ff " +
                "bc1b14ff 017740ff 8e5e00ff c02f4aff fcf9f9ff fcf9f9ff 1d131473 ffb35cff ff8fc0ff fffbfcff",
        ),
        StoryNamedTheme(
            "pool-party",
            "Pool Party",
            "Bright water, orange float.",
            "cadde2ff e5f3f7ff cfe4eaff abcbd3ff 1b2022ff 525a5cff 596163ff d53b03ff f9fafbff 822000ff " +
                "b73000ff 016e3bff 845600ff b62443ff f9fafbff f9fafbff 0f181a73 2cc7e0ff 2cc7e0ff e5f3f7ff",
        ),
        StoryNamedTheme(
            "cloudy",
            "Cloudy",
            "Overcast gray for eyes that hate white.",
            "bbbec1ff d9dbddff c6c9cdff aaaeb4ff 1e1f20ff 4c4d4fff 4c4d4fff 2f4a7aff fafafaff 17305eff " +
                "2f4a7aff 00592eff 6b4500ff 9d0131ff fafafaff fafafaff 15161873 bbbec1ff bbbec1ff d9dbddff",
        ),
        StoryNamedTheme(
            "lilac",
            "Lilac",
            "Spring flowers with green stems.",
            "bfb6e9ff e3deffff d2caf8ff b5abe3ff 1f1e25ff 4d4b55ff 4d4b55ff 257447ff fafafcff 00391cff " +
                "257447ff 00582eff 694501ff 9b0130ff fafafcff fafafcff 16141e73 bfb6e9ff bfb6e9ff e3deffff",
        ),
        StoryNamedTheme(
            "permanent-marker",
            "Permanent Marker",
            "High contrast: black on white, with outlines. High contrast.",
            "e8e8e8ff ffffffff eeeeeeff 858585ff 1f1f1fff 4c4c4cff 4c4c4cff 0038c7ff fafafaff 0038c7ff " +
                "0038c7ff 00582eff 694400ff 9b0130ff fafafaff fafafaff 16161673 e8e8e8ff e8e8e8ff 858585ff",
        ),
    )
}
