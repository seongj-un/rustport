impl SortKey {
    pub fn of(text: &jvm::JString) -> Result<SortKey, jvm::Throwable> {
        for key in SortKey::values() {
            if jvm::JString::from(key.name()).equals_ignore_case(text) {
                return Ok(key);
            }
        }
        Err(UsageException::new(jvm::concat!("cannot sort by ", text)).into())
    }

    pub fn comparator(&self) -> jvm::Comparator<Tab> {
        match self {
            SortKey::Name => jvm::Comparator::comparing(|tab: Tab| Ok(tab.title())),
            SortKey::Owed => jvm::Comparator::comparing_double(|tab: Tab| Ok(tab.owed())).reversed(),
            SortKey::Opened => jvm::Comparator::new(|_: Tab, _: Tab| Ok(0)),
        }
    }
}
