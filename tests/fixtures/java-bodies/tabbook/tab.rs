impl Tab {
    pub fn new(first: jvm::JString) -> Tab {
        let people = jvm::ArrayList::new();
        let lines = jvm::ArrayList::new();
        people.add(first);
        Tab(Rc::new(TabFields { people, lines, paid: jvm::Field::new(0.0) }))
    }

    pub fn share(&self, name: &jvm::JString) {
        self.people.add(name.clone());
    }

    pub fn order(&self, line: &Line) {
        self.lines.add(line.clone());
    }

    pub fn pay(&self, amount: f64) -> Result<(), jvm::Throwable> {
        if !(amount > 0.0) {
            return Err(BookException::new(jvm::concat!("bad payment: ", amount)).into());
        }
        if amount > self.owed() {
            let message = jvm::format!("%s owes %.2f, not %.2f", self.title(), self.owed(), amount)?;
            return Err(BookException::new(message).into());
        }
        self.paid.set(self.paid.get() + amount);
        Ok(())
    }

    pub fn title(&self) -> jvm::JString {
        jvm::JString::join("+", &self.people)
    }

    pub fn orders(&self) -> i32 {
        self.lines.size()
    }

    pub fn charged(&self) -> f64 {
        let costs = self.lines.stream().map_to_double(|line| Ok(line.cost()));
        costs.sum().or_throw()
    }

    pub fn owed(&self) -> f64 {
        self.charged() - self.paid.get()
    }

    pub fn stamps(&self) -> i32 {
        jvm::div(jvm::to_int(self.charged()), Tab::STAMP_EVERY).or_throw()
    }
}
