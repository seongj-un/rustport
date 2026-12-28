package stride

/** The longest bar and its scale, in kilometers. */
private const val WIDEST = 60

/** The cells of the table, its head first. */
fun rows(entries: List<Entry>): List<List<String>> =
    listOf(listOf("day", "what", "km", "time", "pace", "note")) + entries.map { entry ->
        listOf(
            "${entry.day}",
            entry.kind,
            if (entry is Rest) "" else "%.2f".format(entry.distance),
            entry.time?.clock().orEmpty(),
            entry.pace?.clock().orEmpty(),
            entry.note.orEmpty(),
        )
    }

fun csv(entries: List<Entry>): String = buildString {
    appendLine("day,what,km,seconds,note")
    for (entry in entries) {
        append("${entry.day},${entry.kind},${entry.distance},${entry.time ?: ""},")
        appendLine(entry.note?.quoted() ?: "")
    }
}

fun summary(summary: Summary, goal: Double? = null): String = buildString {
    if (summary.weeks.isNotEmpty()) {
        append(bars(summary.weeks))
        appendLine("kinds: ${summary.kinds}")
        appendLine("places: ${summary.places}")
    }
    for ((band, pace) in summary.bestPaces) {
        appendLine("best pace over $band km: ${pace.clock()}/km")
    }
    val longest = summary.longest
    if (longest == null) {
        appendLine("longest: no runs")
    } else {
        appendLine("longest: ${longest.km} km on day ${longest.day}${longest.place?.let { ", $it" } ?: ""}")
    }
    goal?.let { appendLine("goal: %.1f%% of %s km".format(summary.km / it * 100, it)) }
    append("km in all: ").appendLine(summary.km)
}

/** A bar for each week, one [mark] for [every] full kilometers, and the scale. */
fun bars(weeks: List<Pair<Int, Double>>, mark: Char = '=', every: Int = 2): String = buildString {
    val end = minOf(weeks.maxOf { (_, km) -> km }.toInt(), WIDEST)
    for ((week, km) in weeks) {
        append("week %2d |".format(week))
        for (at in every..minOf(km.toInt(), end) step every) append(mark)
        appendLine(" %.1f".format(km))
    }
    val scale = (0..end step every * 5).joinToString("") { "$it".padEnd(5) }
    appendLine((" ".repeat(9) + scale).trimEnd())
}
