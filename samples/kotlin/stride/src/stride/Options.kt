package stride

const val USAGE = "usage: stride [--by day|km|pace] [--goal KM] [--csv] [-o FILE] [-k] [FILE ...]"

/** The command line. [out] is null when the table goes to stdout. */
data class Options(
    val files: List<String> = listOf("-"),
    val order: String = "day",
    val goal: Double? = null,
    val out: String? = null,
    val csv: Boolean = false,
    val keepGoing: Boolean = false,
)

fun parseOptions(args: Array<String>): Options {
    val left = ArrayDeque(args.asList())
    val files = mutableListOf<String>()
    var options = Options()
    while (left.isNotEmpty()) {
        val arg = left.removeFirst()
        fun value() = left.removeFirstOrNull() ?: throw UsageException("$arg needs a value")
        options = when {
            arg == "--csv" -> options.copy(csv = true)
            arg == "-k" -> options.copy(keepGoing = true)
            arg == "-o" -> options.copy(out = value())
            arg == "--by" -> options.copy(order = order(value()))
            arg == "--goal" -> options.copy(goal = goal(value()))
            arg.startsWith("-") && arg != "-" -> throw UsageException("unknown option: $arg")
            else -> options.also { files += arg }
        }
    }
    return if (files.isEmpty()) options else options.copy(files = files)
}

private fun order(name: String): String =
    name.lowercase().takeIf { it in ORDERS }
        ?: throw UsageException("cannot sort by $name, only by ${ORDERS.keys.joinToString(" or ")}")

private fun goal(text: String): Double {
    val km = text.toDoubleOrNull() ?: throw UsageException("not a distance: $text")
    if (km <= 0) throw UsageException("a goal is more than $km km")
    return km
}
