impl CsvReport {
    pub fn render(&self, book: &TabBook, tabs: &jvm::List<Tab>) -> jvm::JString {
        let comma = ',' as u16;
        let out = jvm::StringBuilder::from_text("tab,orders,charged,owed\n");
        for tab in tabs {
            out.append(&CsvReport::quoted(&tab.title())).append(&comma);
            out.append(&tab.orders()).append(&comma);
            out.append(&tab.charged()).append(&comma);
            out.append(&tab.owed()).append(&('\n' as u16));
        }
        out.to_jstring()
    }

    pub fn quoted(text: &jvm::JString) -> jvm::JString {
        let quote = '"' as u16;
        if text.index_of(',' as u16) < 0 && text.index_of(quote) < 0 {
            return text.clone();
        }
        jvm::concat!(quote, text.replace("\"", "\"\""), quote)
    }
}
