package stride

import java.io.File

private val BLANKS = Regex("\\s+")

/** Collects the entries of log files; the day goes on from file to file. */
class LogReader(private val keepGoing: Boolean = false) {
    val entries = mutableListOf<Entry>()

    /** How many bad lines were left out. */
    var skipped = 0
        private set

    private var day = 1

    /** Reads one file, or stdin for "-". */
    fun read(name: String) {
        if (name == "-") {
            readLines(name, generateSequence(::readlnOrNull))
        } else {
            File(name).bufferedReader().use { readLines(name, it.lineSequence()) }
        }
    }

    private fun readLines(name: String, lines: Sequence<String>) {
        lines.forEachIndexed { index, line ->
            try {
                enter(line.substringBefore('#').trim())
            } catch (e: LogException) {
                val problem = "$name:${index + 1}: ${e.message}"
                if (!keepGoing) throw LogException(problem)
                skipped++
                System.err.println("skipped $problem")
            }
        }
    }

    private fun enter(text: String) {
        if (text.isEmpty()) return
        val words = text.split(BLANKS)
        when (val what = words[0]) {
            "day" -> day = laterDay(words.getOrNull(1))
            "run" -> entries += run(words)
            "swim" -> entries += swim(words)
            "rest" -> entries += Rest(day, why = words.drop(1).joinToString(" ").ifEmpty { null })
            else -> throw LogException("unknown entry: $what")
        }
    }

    private fun laterDay(word: String?): Int {
        val next = word?.toIntOrNull() ?: throw LogException("which day is \"${word.orEmpty()}\"?")
        if (next < day) throw LogException("day $next comes after day $day")
        return next
    }

    private fun run(words: List<String>): Run {
        if (words.size !in 3..4) throw LogException("expected run KM TIME [PLACE]")
        val km = words[1].toDoubleOrNull()?.takeIf { it > 0 }
            ?: throw LogException("not a distance: ${words[1]}")
        return Run(day, km, seconds(words[2]), place = words.getOrNull(3))
    }

    private fun swim(words: List<String>): Swim {
        if (words.size !in 3..4) throw LogException("expected swim LAPS TIME [POOL]")
        val laps = words[1].toIntOrNull()?.takeIf { it > 0 }
            ?: throw LogException("not a number of laps: ${words[1]}")
        val seconds = if (words[2] == "-") null else seconds(words[2])
        val pool = words.getOrNull(3) ?: return Swim(day, laps, seconds)
        val meters = pool.removeSuffix("m").toIntOrNull()?.takeIf { it > 0 }
            ?: throw LogException("not a pool: $pool")
        return Swim(day, laps, seconds, pool = meters)
    }

    private fun seconds(word: String): Int =
        word.toSeconds() ?: throw LogException("not a time: $word")
}
