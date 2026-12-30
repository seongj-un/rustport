impl Main {
    pub fn main(args: &jvm::Array<jvm::JString>) -> Result<(), jvm::Throwable> {
        let tally = Tally::new();
        let input = jvm::BufferedReader::new(jvm::InputStreamReader::new(jvm::system::input()));
        let done = jvm::attempt(|| {
            let read = jvm::attempt(|| {
                while let Some(line) = input.read_line()? {
                    Main::set_lines(Main::lines().wrapping_add(1));
                    tally.add(&line.trim())?;
                }
                Ok(())
            });
            match read {
                Err(e) if BadLine::catch(&e).is_some() || e.is_instance("java.lang.NumberFormatException") => {
                    let message = jvm::concat!("line ", Main::lines(), ": ", e.get_message());
                    jvm::system::err_println(&message);
                    jvm::system::exit(2)
                }
                read => read,
            }
        });
        input.close()?;
        done?;
        jvm::system::out_println(&jvm::concat!(tally.counts(), " ", tally.total()));
        Ok(())
    }
}
