impl BadLine {
    pub fn new(line: jvm::JString) -> BadLine {
        let message = jvm::concat!("no number: ", line);
        BadLine::with_super(jvm::Throwable::new("java.lang.Exception", message))
    }
}
