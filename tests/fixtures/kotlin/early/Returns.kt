package returns

class Early {
    var name: String? = null
    constructor(stop: Boolean) { if (stop) return; name = "set" }
}
class ReadFirst {
    val before: String = text()
    val name: String = "x".trim()
    private fun text() = name
}
fun start() {
    println(Early(true).name)
    println(ReadFirst().before)
}
