package stride

/** What the entries come to. */
class Summary(entries: List<Entry>) {
    private val runs = entries.filterIsInstance<Run>()

    val km: Double = entries.sumOf { it.distance }

    val longest: Run? = runs.maxByOrNull { it.km }

    /** How many entries of each kind, in the order they first came. */
    val kinds = mutableMapOf<String, Int>()

    /** The kilometers run at each place, in the map's own order. */
    val places = HashMap<String, Double>()

    /** The kilometers of every week from the first to the last one. */
    val weeks: List<Pair<Int, Double>>

    /** The best pace for each band of five kilometers ("5-10"). */
    val bestPaces: Map<String, Int> = runs
        .groupBy { it.km.toInt() / 5 * 5 }
        .toList()
        .sortedBy { (from, _) -> from }
        .associate { (from, band) -> "$from-${from + 5}" to band.minOf { it.pace!! } }

    init {
        for (entry in entries) {
            kinds[entry.kind] = (kinds[entry.kind] ?: 0) + 1
        }
        for (run in runs) {
            run.place?.let { places.merge(it, run.km, Double::plus) }
        }
        val byWeek = entries.groupBy { (it.day - 1) / 7 + 1 }
        weeks = if (byWeek.isEmpty()) emptyList() else (byWeek.keys.min()..byWeek.keys.max())
            .map { week -> week to byWeek[week].orEmpty().sumOf { it.distance } }
    }
}
