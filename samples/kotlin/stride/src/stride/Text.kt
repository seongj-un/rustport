package stride

/** "1:15" -> 75, "1:01:15" -> 3675; null when it is no time. */
fun String.toSeconds(): Int? {
    val parts = split(':').map { it.toIntOrNull() ?: return null }
    if (parts.size !in 2..3 || parts.any { it < 0 } || parts.drop(1).any { it >= 60 }) return null
    return parts.fold(0) { sum, part -> sum * 60 + part }
}

/** 75 -> "1:15", 3675 -> "1:01:15". */
fun Int.clock(): String =
    if (this < 3600) "%d:%02d".format(this / 60, this % 60)
    else "%d:%02d:%02d".format(this / 3600, this / 60 % 60, this % 60)

/** Quoted where a comma or a quote needs it. */
fun String.quoted(): String =
    if (any { it in ",\"" }) "\"${replace("\"", "\"\"")}\"" else this

/** The rows in columns; those in [right] line up on the right. */
fun table(rows: List<List<String>>, gap: String = "  ", right: Set<Int> = emptySet()): String {
    val widths = rows.first().indices.map { column -> rows.maxOf { it[column].length } }
    return rows.joinToString("") { row ->
        row.mapIndexed { column, cell ->
            if (column in right) cell.padStart(widths[column]) else cell.padEnd(widths[column])
        }.joinToString(gap).trimEnd() + "\n"
    }
}
