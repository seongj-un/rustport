impl TextReport {
    pub fn render(&self, book: &TabBook, tabs: &jvm::List<Tab>) -> jvm::JString {
        let out = jvm::StringBuilder::new();
        let head = jvm::format!("%-16s %6s %10s %10s %6s%n", "tab", "orders", "charged", "owed", "stamps");
        out.append(&head.or_throw());
        for tab in tabs {
            let row = jvm::format!(
                "%-16s %6d %10.2f %10.2f %6d%n",
                tab.title(),
                tab.orders(),
                tab.charged(),
                tab.owed(),
                tab.stamps()
            );
            out.append(&row.or_throw());
        }
        out.append("people:\n");
        for entry in &book.people().entry_set() {
            out.append("  ").append(&entry.get_key());
            out.append(" -> ").append(&entry.get_value().title()).append(&('\n' as u16));
        }
        out.append("sold: ").append(&book.sold()).append(&('\n' as u16));
        out.to_jstring()
    }
}
