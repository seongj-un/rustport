import java.util.function.IntSupplier

/** Reads and sets its own fields only, and calls what is not its own. */
class Quiet {
    var n: Int
    var m: Int

    constructor(n: Int) {
        this.n = n
        m = this.n + twice(n)
        m += Math.max(n, m)
    }
}

class Two {
    var name: String = "x"

    constructor() {
    }

    constructor(n: Int) {
        show()
    }

    constructor(s: String) : this(1) {
    }

    constructor(b: Boolean) : this() {
    }

    private fun show() {
        println(name)
    }
}

open class Mid {
    var n: Int = 1

    constructor(b: Boolean) {
    }

    constructor(n: Int) {
        next(this)
    }
}

class Below : Mid {
    constructor() : super(true) {
    }

    constructor(n: Int) : super(n) {
    }

    fun read(): Int = n
}

/** What it calls does nothing with the object, but runs on it. */
class Idle {
    var n: Int

    constructor(n: Int) {
        nothing()
        this.n = n
    }

    fun nothing() {
    }
}

/** A method of the class above, and one of every object. */
class Upper {
    val size: Int

    constructor() {
        size = toString().length + n()
    }

    fun n(): Int = 1

    override fun toString(): String = "upper"
}

class Later {
    var n: Int = 0
    var read: IntSupplier

    constructor(n: Int) {
        read = IntSupplier { this.n }
    }

    constructor(s: String) {
        read = IntSupplier { 1 }
    }
}

class Whole {
    var n: Int = 1

    inner class Part {
        fun read(): Int = n
    }

    constructor() {
        next(Part())
    }
}

/** Another object of the same class is not this one. */
class Linked {
    val size: Int

    constructor(next: Linked?) {
        size = if (next == null) 1 else next.count() + 1
    }

    fun count(): Int = size
}

val ALL: MutableList<Any> = mutableListOf()

fun next(of: Any): Int {
    ALL.add(of)
    return ALL.size
}

fun twice(n: Int): Int = n * 2

fun main(args: Array<String>) {
    println(Quiet(1).m)
    Two(1)
    Two("a")
    Two(true)
    println(Below().read() + Below(1).read())
    println(Idle(1).n)
    println(Upper().size)
    println(Later(1).read.asInt + Later("a").read.asInt)
    Whole()
    println(Linked(null).count())
}
