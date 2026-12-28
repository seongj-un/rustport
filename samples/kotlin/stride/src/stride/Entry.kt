package stride

import kotlin.math.roundToInt

/** One line of a training log. */
sealed interface Entry {
    val day: Int
}

data class Run(override val day: Int, val km: Double, val seconds: Int, val place: String?) : Entry

data class Swim(override val day: Int, val laps: Int, val seconds: Int?, val pool: Int = 25) : Entry

data class Rest(override val day: Int, val why: String? = null) : Entry

val Entry.kind: String
    get() = when (this) {
        is Run -> "run"
        is Swim -> "swim"
        is Rest -> "rest"
    }

val Entry.distance: Double
    get() = when (this) {
        is Run -> km
        is Swim -> laps * pool / 1000.0
        is Rest -> 0.0
    }

val Entry.time: Int?
    get() = when (this) {
        is Run -> seconds
        is Swim -> seconds
        is Rest -> null
    }

val Entry.note: String?
    get() = when (this) {
        is Run -> place
        is Swim -> if (pool == 25) null else "$pool m pool"
        is Rest -> why
    }

/** Seconds per kilometer; null without a time or a distance. */
val Entry.pace: Int?
    get() = time?.takeIf { distance > 0 }?.let { (it / distance).roundToInt() }

/** The orders `--by` knows. */
val ORDERS: Map<String, Comparator<Entry>> = mapOf(
    "day" to compareBy { it.day },
    "km" to compareByDescending<Entry> { it.distance }.thenBy { it.day },
    "pace" to compareBy<Entry, Int?>(nullsLast()) { it.pace }.thenByDescending { it.distance },
)
