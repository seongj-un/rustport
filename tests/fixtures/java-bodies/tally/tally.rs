impl Tally {
    pub fn new() -> Tally {
        Tally(Rc::new(TallyFields { counts: jvm::HashMap::new(), total: jvm::Field::new(0) }))
    }

    pub fn add(&self, line: &jvm::JString) -> Result<(), jvm::Throwable> {
        let at = line.index_of('=' as u16);
        if at < 0 {
            return Err(BadLine::new(line.clone()).into());
        }
        let n = jvm::integer::parse_int(&line.substring_from(at.wrapping_add(1))?)?;
        self.total.set(self.total.get().wrapping_add(n));
        let add = |a: i32, b: i32| Ok(a.wrapping_add(b));
        self.counts.merge(line.substring(0, at)?, n, add)?;
        Ok(())
    }

    pub fn counts(&self) -> jvm::Map<jvm::JString, i32> {
        self.counts.clone()
    }

    pub fn total(&self) -> i32 {
        self.total.get()
    }
}
