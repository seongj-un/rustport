package menu

fun menu() {
    val line = readln()
    try {
        if (line == "v") { println("view"); menu() }
    } catch (e: Exception) { println("An error occurred: ${e.message}") }
}
fun start() { menu(); println("bye") }
