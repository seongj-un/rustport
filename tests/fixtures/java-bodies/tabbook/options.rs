impl Options {
    pub fn parse(args: &jvm::Array<jvm::JString>) -> Result<Options, jvm::Throwable> {
        let files: jvm::List<jvm::JString> = jvm::ArrayList::new();
        let mut report: Report = TextReport::new().into();
        let mut by = SortKey::Opened;
        let mut limit = 20.0;
        let mut out = None;
        let mut keep_going = false;
        let mut i = 0i32;
        while i < args.length() {
            let arg = args.get(i).or_throw();
            i = i.wrapping_add(1);
            // `value(args, i++, arg)`
            let mut value = || {
                let at = i;
                i = i.wrapping_add(1);
                Options::value(args, at, &arg)
            };
            match arg.to_string().as_str() {
                "--csv" => report = CsvReport::new().into(),
                "-k" => keep_going = true,
                "--by" => by = SortKey::of(&value()?)?,
                "--limit" => limit = Options::amount(&value()?)?,
                "-o" => out = Some(value()?),
                _ => {
                    if arg.starts_with("-") && arg.length() > 1 {
                        return Err(UsageException::new(jvm::concat!("unknown option: ", arg)).into());
                    }
                    files.add(arg);
                }
            }
        }
        if files.is_empty() {
            files.add("-".into());
        }
        Ok(Options::new(files, report, by, limit, out, keep_going))
    }

    pub fn value(
        args: &jvm::Array<jvm::JString>,
        at: i32,
        option: &jvm::JString,
    ) -> Result<jvm::JString, jvm::Throwable> {
        if at >= args.length() {
            return Err(UsageException::new(jvm::concat!(option, " needs a value")).into());
        }
        Ok(args.get(at).or_throw())
    }

    pub fn amount(text: &jvm::JString) -> Result<f64, jvm::Throwable> {
        match jvm::attempt(|| jvm::double::parse_double(text)) {
            Err(e) if e.is_instance("java.lang.NumberFormatException") => {
                Err(UsageException::new(jvm::concat!("not an amount: ", text)).into())
            }
            parsed => parsed,
        }
    }
}
