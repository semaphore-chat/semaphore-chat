package app.semaphorechat.android.screens

/** Core's words as the app hands them over; this module's tests don't load core. */
val TEST_ENTRANCE_WORDS = EntranceWords(
    title = "Entrance sound",
    none = "None",
    preview = "Play",
    stop = "Stop",
    yourSound = "Your sound",
    empty = "No sounds yet. An admin can add some in community settings.",
    deleted = "The sound you picked was deleted. Pick another one.",
    noRight = "You can't use the soundboard in this community, so no sound plays when you join.",
    loadFailed = "Couldn't load your entrance sound.",
    tryAgain = "Try again",
    saveFailed = "Couldn't save your entrance sound. Try again.",
    oldServer = "This server doesn't have entrance sounds yet. It needs an update.",
    switch = "Play entrance sounds",
    switchHelp = "Sounds people picked for when they join. To silence one person, use \"Mute soundboard\" in their menu.",
)
