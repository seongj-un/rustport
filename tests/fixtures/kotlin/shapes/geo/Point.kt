package geo

import kotlin.math.sqrt

/** A place on the grid. */
data class Point(val x: Int, val y: Int) : Comparable<Point> {
    operator fun plus(other: Point): Point = Point(x + other.x, y + other.y)

    operator fun get(i: Int): Int = when (i) {
        0 -> x
        1 -> y
        else -> throw IndexOutOfBoundsException("$i")
    }

    infix fun dist(o: Point): Double {
        val dx = x - o.x
        val dy = y - o.y
        return sqrt((dx * dx + dy * dy).toDouble())
    }

    override fun compareTo(other: Point): Int = compareValuesBy(this, other, { it.x }, { it.y })

    companion object {
        const val DIMS = 2
        val ZERO = Point(0, 0)

        fun of(text: String): Point {
            val (a, b) = text.split(",").map { it.trim().toInt() }
            return Point(a, b)
        }
    }
}
