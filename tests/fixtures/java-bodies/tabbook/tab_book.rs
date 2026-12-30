impl TabBook {
    pub fn new() -> TabBook {
        TabBook(Rc::new(TabBookFields {
            by_person: jvm::HashMap::new(),
            opened: jvm::ArrayList::new(),
            sold: jvm::TreeMap::new().into(),
        }))
    }

    pub fn order(&self, person: &jvm::JString, line: &Line) {
        let tab = match self.by_person.get(person) {
            Some(tab) => tab,
            None => {
                let tab = Tab::new(person.clone());
                self.by_person.put(person.clone(), tab.clone());
                self.opened.add(tab.clone());
                tab
            }
        };
        tab.order(line);
        let add = |a: i32, b: i32| Ok(a.wrapping_add(b));
        self.sold.merge(line.item(), line.quantity(), add).or_throw();
    }

    pub fn join(&self, host: &jvm::JString, guest: &jvm::JString) -> Result<(), jvm::Throwable> {
        let tab = self.find(host)?;
        if self.by_person.put_if_absent(guest.clone(), tab.clone()).is_some() {
            return Err(BookException::new(jvm::concat!(guest, " already has a tab")).into());
        }
        tab.share(guest);
        Ok(())
    }

    pub fn pay(&self, person: &jvm::JString, amount: f64) -> Result<(), jvm::Throwable> {
        self.find(person)?.pay(amount)
    }

    pub fn find(&self, person: &jvm::JString) -> Result<Tab, jvm::Throwable> {
        match self.by_person.get(person) {
            Some(tab) => Ok(tab),
            None => Err(BookException::new(jvm::concat!("no tab for ", person)).into()),
        }
    }

    pub fn tabs(&self, by: SortKey) -> jvm::List<Tab> {
        let sorted = jvm::ArrayList::from(&self.opened);
        sorted.sort(&by.comparator());
        sorted
    }

    pub fn people(&self) -> jvm::Map<jvm::JString, Tab> {
        jvm::collections::unmodifiable_map(&self.by_person)
    }

    pub fn sold(&self) -> jvm::Map<jvm::JString, i32> {
        jvm::collections::unmodifiable_map(&self.sold)
    }

    pub fn owed(&self) -> f64 {
        let mut total = 0.0;
        for tab in &self.opened {
            total += tab.owed();
        }
        total
    }
}
