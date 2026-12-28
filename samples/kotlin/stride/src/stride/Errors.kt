package stride

/** A command line that makes no sense. */
class UsageException(message: String) : Exception(message)

/** A log line that cannot be read. */
class LogException(message: String) : Exception(message)
