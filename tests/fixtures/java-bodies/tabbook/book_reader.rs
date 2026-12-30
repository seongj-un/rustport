impl BookReader {
    pub fn new(book: TabBook, keep_going: bool) -> BookReader {
        BookReader(Rc::new(BookReaderFields { book, keep_going, problems: jvm::Field::new(0) }))
    }

    pub fn problems(&self) -> i32 {
        self.problems.get()
    }

    pub fn read(&self, file: &jvm::JString) -> Result<(), jvm::Throwable> {
        let input = if *file == "-" {
            jvm::BufferedReader::new(jvm::InputStreamReader::new(jvm::system::input()))
        } else {
            jvm::files::new_buffered_reader(&jvm::Path::of(file, &[])?)?
        };
        let read = jvm::attempt(|| {
            let mut number = 0i32;
            while let Some(text) = input.read_line()? {
                number = number.wrapping_add(1);
                let Err(e) = jvm::attempt(|| self.enter(&text.strip())) else {
                    continue;
                };
                if BookException::catch(&e).is_none() && !e.is_instance("java.lang.IllegalArgumentException") {
                    return Err(e);
                }
                let problem = jvm::concat!(file, ":", number, ": ", e.get_message());
                if !self.keep_going {
                    return Err(BookException::new(problem).into());
                }
                self.problems.set(self.problems.get().wrapping_add(1));
                jvm::system::err_println(&jvm::concat!("skipped ", problem));
            }
            Ok(())
        });
        let closed = input.close();
        if let (Err(e), Err(closing)) = (&read, &closed) {
            e.add_suppressed(closing)?;
        }
        read.and(closed)
    }

    pub fn enter(&self, text: &jvm::JString) -> Result<(), jvm::Throwable> {
        if text.is_empty() || text.char_at(0)? == '#' as u16 {
            return Ok(());
        }
        let words = BookReader::words(text)?;
        let first = words.get(0)?;
        match first.to_string().as_str() {
            "order" => {
                BookReader::need(&words, 5, &"order PERSON ITEM QUANTITY PRICE".into())?;
                let quantity = jvm::integer::parse_int(&words.get(3)?)?;
                let price = jvm::double::parse_double(&words.get(4)?)?;
                let person = words.get(1)?;
                self.book.order(&person, &Line::new(words.get(2)?, quantity, price)?);
                Ok(())
            }
            "join" => {
                BookReader::need(&words, 3, &"join HOST GUEST".into())?;
                self.book.join(&words.get(1)?, &words.get(2)?)
            }
            "pay" => {
                BookReader::need(&words, 3, &"pay PERSON AMOUNT".into())?;
                let person = words.get(1)?;
                self.book.pay(&person, jvm::double::parse_double(&words.get(2)?)?)
            }
            _ => Err(BookException::new(jvm::concat!("unknown entry: ", first)).into()),
        }
    }

    pub fn need(
        words: &jvm::Array<jvm::JString>,
        count: i32,
        form: &jvm::JString,
    ) -> Result<(), jvm::Throwable> {
        if words.length() != count {
            let message = jvm::concat!("expected ", form, ", got ", words.length(), " words");
            return Err(BookException::new(message).into());
        }
        Ok(())
    }

    /// `text.split("\\s+")`, which the runtime does not have, of a text that
    /// has no space at either end.
    fn words(text: &jvm::JString) -> Result<jvm::Array<jvm::JString>, jvm::Throwable> {
        let (mut words, mut start) = (Vec::new(), 0);
        for at in 0..text.length() {
            if matches!(text.char_at(at)?, 9..=13 | 32) {
                if start < at {
                    words.push(text.substring(start, at)?);
                }
                start = at + 1;
            }
        }
        words.push(text.substring_from(start)?);
        Ok(jvm::Array::of(words))
    }
}
