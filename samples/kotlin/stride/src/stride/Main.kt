package stride

import java.io.File
import java.io.IOException
import kotlin.system.exitProcess

/** Reads training logs and prints what was done, week by week. */
fun main(args: Array<String>) {
    exitProcess(stride(args))
}

private fun stride(args: Array<String>): Int =
    try {
        val options = parseOptions(args)
        val reader = LogReader(options.keepGoing)
        options.files.forEach(reader::read)
        show(reader.entries, options)
        if (reader.skipped == 0) 0 else 1
    } catch (e: UsageException) {
        System.err.println("stride: ${e.message}")
        System.err.println(USAGE)
        2
    } catch (e: LogException) {
        System.err.println("stride: ${e.message}")
        1
    } catch (e: IOException) {
        System.err.println("stride: cannot use a file: ${e.message}")
        1
    }

private fun show(entries: List<Entry>, options: Options) {
    val sorted = entries.sortedWith(ORDERS.getValue(options.order))
    val text = if (options.csv) csv(sorted) else table(rows(sorted), right = setOf(0, 2, 3, 4))
    if (options.out == null) {
        print(text)
    } else {
        File(options.out).bufferedWriter().use { it.write(text) }
        println("wrote ${options.out}: ${entries.size} entries")
    }
    if (!options.csv || options.out != null) {
        print(summary(Summary(entries), options.goal))
    }
}
