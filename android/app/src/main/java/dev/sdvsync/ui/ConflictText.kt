package dev.sdvsync.ui

import java.text.DateFormat
import java.util.Date
import uniffi.sdv_sync_core.FarmStatus

/**
 * The conflict dialog's body: both copies' in-game dates and when the cloud copy
 * was uploaded, so the user has something to choose by. Neutral wording: a first
 * sync where the copies differ is a conflict too, with no "last sync" before it.
 */
fun conflictText(farm: FarmStatus, formatTime: (Long) -> String = ::localTime): String {
    val phone = farm.phoneDay ?: "date unknown"
    val uploaded = farm.cloudSavedUnix?.let { " (uploaded ${formatTime(it)})" } ?: ""
    val cloud = (farm.cloudDay ?: "date unknown") + uploaded
    return "The phone and Steam Cloud copies differ.\n\n" +
        "Phone: $phone\n" +
        "Steam Cloud: $cloud\n\n" +
        "Which copy should win?"
}

private fun localTime(unix: Long): String =
    DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(unix * 1000))
