impl Line {
    pub fn new(item: jvm::JString, quantity: i32, price: f64) -> Result<Line, jvm::Throwable> {
        let bad = |message| jvm::Throwable::new("java.lang.IllegalArgumentException", message);
        if quantity <= 0 {
            return Err(bad(jvm::concat!("quantity must be positive: ", quantity)));
        }
        if !(price >= 0.0) || jvm::double::is_infinite(price) {
            return Err(bad(jvm::concat!("bad price: ", price)));
        }
        Ok(Line { item, quantity, price })
    }

    pub fn cost(&self) -> f64 {
        self.quantity as f64 * self.price
    }
}
