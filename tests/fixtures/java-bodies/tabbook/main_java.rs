impl Main {
    pub fn main(args: &jvm::Array<jvm::JString>) -> Result<(), jvm::Throwable> {
        jvm::system::exit(Main::run(args)?)
    }

    pub fn run(args: &jvm::Array<jvm::JString>) -> Result<i32, jvm::Throwable> {
        let done = jvm::attempt(|| {
            let options = Options::parse(args)?;
            let book = TabBook::new();
            let reader = BookReader::new(book.clone(), options.keep_going());
            for file in &options.files() {
                reader.read(&file)?;
            }
            Main::print(&book, &options)?;
            Ok(if reader.problems() > 0 { 1 } else { 0 })
        });
        let e = match done {
            Ok(status) => return Ok(status),
            Err(e) => e,
        };
        if let Some(e) = UsageException::catch(&e) {
            jvm::system::err_println(&jvm::concat!("tabbook: ", e.get_message()));
            jvm::system::err_println(Options::USAGE);
            return Ok(2);
        }
        if e.is_instance("java.nio.file.NoSuchFileException") {
            jvm::system::err_println(&jvm::concat!("tabbook: no such file or folder: ", e.get_message()));
            return Ok(1);
        }
        if BookException::catch(&e).is_some() || e.is_instance("java.io.IOException") {
            jvm::system::err_println(&jvm::concat!("tabbook: ", e.get_message()));
            return Ok(1);
        }
        Err(e)
    }

    pub fn print(book: &TabBook, options: &Options) -> Result<(), jvm::Throwable> {
        let tabs = book.tabs(options.by());
        let text = options.report().render(book, &tabs);
        match options.out() {
            None => jvm::system::out_print(&text),
            Some(out) => {
                let path = jvm::Path::of(&out, &[]).or_throw();
                jvm::files::rt_write_string(&path, &text, &[])?;
                jvm::system::out_println(&jvm::concat!("wrote ", out, ": ", tabs.size(), " tabs"));
            }
        }
        let limit = options.limit();
        let late = tabs.stream().filter(move |tab: Tab| Ok(tab.owed() > limit));
        let late = late.map(|tab: Tab| Ok(tab.title()));
        let late = late.collect(&jvm::collectors::joining(", ")).or_throw();
        if !late.is_empty() {
            jvm::system::out_println(&jvm::concat!("over ", options.limit(), ": ", late));
        }
        jvm::system::out_print("owed in all: ");
        jvm::system::out_println(&book.owed());
        Ok(())
    }
}
