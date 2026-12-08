//! `csv` with the `excel` dialect: `reader` and `DictReader` parse like
//! CPython's `_csv` state machine (quotes, doubled quotes, line breaks
//! inside quotes, `line_num` counting physical lines, the same
//! `csv.Error` messages); `writer` and `DictWriter` quote minimally and
//! end rows with `\r\n`.

use indexmap::IndexMap;

use super::{PyErr, TextIO, repr_str};

/// `csv.field_size_limit()`.
pub const FIELD_LIMIT: usize = 131_072;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    StartRecord,
    StartField,
    InField,
    InQuotedField,
    QuoteInQuotedField,
    EatCrnl,
}

/// `csv.reader(f)`: rows as lists of strings, `[]` for a blank line.
/// A clone reads the same stream on from where the original is (Python
/// shares the one object; a clone is only there so that classes holding a
/// reader can derive `Clone`).
#[derive(Clone)]
pub struct Reader {
    input: TextIO,
    /// `reader.line_num`: lines read from the input so far.
    pub line_num: usize,
    state: State,
    field: String,
    fields: Vec<String>,
}

impl Reader {
    pub fn new(input: TextIO) -> Reader {
        Reader {
            input,
            line_num: 0,
            state: State::StartRecord,
            field: String::new(),
            fields: Vec::new(),
        }
    }

    fn error(message: &str) -> PyErr {
        PyErr::new("csv.Error", message)
    }

    fn save_field(&mut self) {
        self.fields.push(std::mem::take(&mut self.field));
    }

    fn add_char(&mut self, c: char) -> Result<(), PyErr> {
        if self.field.chars().count() >= FIELD_LIMIT {
            return Err(Reader::error(&format!(
                "field larger than field limit ({FIELD_LIMIT})"
            )));
        }
        self.field.push(c);
        Ok(())
    }

    /// One character, or the end of a line (`None`).
    fn process(&mut self, c: Option<char>) -> Result<(), PyErr> {
        let line_break = |c: Option<char>| matches!(c, Some('\n' | '\r'));
        let mut state = self.state;
        if state == State::StartRecord {
            match c {
                None => return Ok(()),
                Some('\n' | '\r') => {
                    self.state = State::EatCrnl;
                    return Ok(());
                }
                _ => state = State::StartField,
            }
        }
        match state {
            State::StartField => {
                if c.is_none() || line_break(c) {
                    self.save_field();
                    self.state = if c.is_none() {
                        State::StartRecord
                    } else {
                        State::EatCrnl
                    };
                } else if c == Some('"') {
                    self.state = State::InQuotedField;
                } else if c == Some(',') {
                    self.save_field();
                    self.state = State::StartField;
                } else {
                    self.add_char(c.unwrap_or_default())?;
                    self.state = State::InField;
                }
            }
            State::InField => {
                if c.is_none() || line_break(c) {
                    self.save_field();
                    self.state = if c.is_none() {
                        State::StartRecord
                    } else {
                        State::EatCrnl
                    };
                } else if c == Some(',') {
                    self.save_field();
                    self.state = State::StartField;
                } else {
                    self.add_char(c.unwrap_or_default())?;
                    self.state = State::InField;
                }
            }
            State::InQuotedField => match c {
                None => {}
                Some('"') => self.state = State::QuoteInQuotedField,
                Some(ch) => self.add_char(ch)?,
            },
            State::QuoteInQuotedField => {
                if c == Some('"') {
                    self.add_char('"')?;
                    self.state = State::InQuotedField;
                } else if c == Some(',') {
                    self.save_field();
                    self.state = State::StartField;
                } else if c.is_none() || line_break(c) {
                    self.save_field();
                    self.state = if c.is_none() {
                        State::StartRecord
                    } else {
                        State::EatCrnl
                    };
                } else {
                    // Not strict: the character after the closing quote
                    // joins the field.
                    self.add_char(c.unwrap_or_default())?;
                    self.state = State::InField;
                }
            }
            State::EatCrnl => {
                if line_break(c) {
                } else if c.is_none() {
                    self.state = State::StartRecord;
                } else {
                    return Err(Reader::error(
                        "new-line character seen in unquoted field - do you need to open the file with newline=''?",
                    ));
                }
            }
            State::StartRecord => unreachable!("handled above"),
        }
        Ok(())
    }

    fn reset(&mut self) {
        self.state = State::StartRecord;
        self.field.clear();
        self.fields.clear();
    }

    /// `next(reader)`: the next row, `None` at the end of the input.
    pub fn next_row(&mut self) -> Result<Option<Vec<String>>, PyErr> {
        self.reset();
        loop {
            let line = self.input.readline()?;
            if line.is_empty() {
                // End of input: a quoted field left open still makes a
                // row (the dialect is not strict).
                if !self.field.is_empty() || self.state == State::InQuotedField {
                    self.save_field();
                    return Ok(Some(std::mem::take(&mut self.fields)));
                }
                return Ok(None);
            }
            self.line_num += 1;
            for c in line.chars() {
                if let Err(e) = self.process(Some(c)) {
                    self.reset();
                    return Err(e);
                }
            }
            if let Err(e) = self.process(None) {
                self.reset();
                return Err(e);
            }
            if self.state == State::StartRecord {
                return Ok(Some(std::mem::take(&mut self.fields)));
            }
        }
    }
}

impl Iterator for Reader {
    type Item = Result<Vec<String>, PyErr>;

    fn next(&mut self) -> Option<Self::Item> {
        self.next_row().transpose()
    }
}

/// A row of `csv.DictReader`: values by field name (`None` where the row
/// was short: `restval`), and the extra values of a long row (what Python
/// keeps under the key `None`: `restkey`).
#[derive(Debug, Clone, PartialEq)]
pub struct DictRow {
    pub values: IndexMap<String, Option<String>>,
    pub rest: Option<Vec<String>>,
}

impl DictRow {
    /// `row[name]`; `KeyError` for a name the header does not have.
    pub fn get(&self, name: &str) -> Result<Option<&str>, PyErr> {
        match self.values.get(name) {
            Some(v) => Ok(v.as_deref()),
            None => Err(PyErr::key_error(name)),
        }
    }

    /// `None in row`: the row had more values than the header.
    pub fn has_rest(&self) -> bool {
        self.rest.is_some()
    }

    /// `None in row.values()`: the row had fewer values than the header.
    pub fn has_missing(&self) -> bool {
        self.values.values().any(Option::is_none)
    }
}

/// `csv.DictReader(f)`: the first row names the fields.
#[derive(Clone)]
pub struct DictReader {
    reader: Reader,
    fieldnames: Option<Vec<String>>,
    header_read: bool,
}

impl DictReader {
    pub fn new(input: TextIO) -> DictReader {
        DictReader {
            reader: Reader::new(input),
            fieldnames: None,
            header_read: false,
        }
    }

    /// `reader.line_num`.
    pub fn line_num(&self) -> usize {
        self.reader.line_num
    }

    /// `reader.fieldnames`: reads the header row on first use; `None` for
    /// an empty input.
    pub fn fieldnames(&mut self) -> Result<Option<Vec<String>>, PyErr> {
        if !self.header_read {
            self.header_read = true;
            self.fieldnames = self.reader.next_row()?;
        }
        Ok(self.fieldnames.clone())
    }

    /// `next(reader)`: the next row (blank lines skipped), `None` at the
    /// end.
    pub fn next_row(&mut self) -> Result<Option<DictRow>, PyErr> {
        if self.reader.line_num == 0 {
            self.fieldnames()?;
        }
        let mut row = match self.reader.next_row()? {
            Some(row) => row,
            None => return Ok(None),
        };
        while row.is_empty() {
            row = match self.reader.next_row()? {
                Some(row) => row,
                None => return Ok(None),
            };
        }
        let names = self.fieldnames.clone().unwrap_or_default();
        let mut values: IndexMap<String, Option<String>> = IndexMap::new();
        for (name, value) in names.iter().zip(row.iter()) {
            values.insert(name.clone(), Some(value.clone()));
        }
        let rest = if row.len() > names.len() {
            Some(row[names.len()..].to_vec())
        } else {
            for name in &names[row.len()..] {
                values.insert(name.clone(), None);
            }
            None
        };
        Ok(Some(DictRow { values, rest }))
    }
}

impl Iterator for DictReader {
    type Item = Result<DictRow, PyErr>;

    fn next(&mut self) -> Option<Self::Item> {
        self.next_row().transpose()
    }
}

/// Quotes a field when the `excel` dialect needs it (a comma, a quote, a
/// line break, or a lone empty field), doubling quotes inside.
fn quote_field(field: &str, only: bool) -> String {
    let needs = field.contains([',', '"', '\r', '\n']) || (only && field.is_empty());
    if needs {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// `csv.writer(f)`. Clones write to the same stream.
#[derive(Clone)]
pub struct Writer {
    output: TextIO,
}

impl Writer {
    pub fn new(output: TextIO) -> Writer {
        Writer { output }
    }

    /// `writer.writerow(row)` with each value already `str()`-ed (`None`
    /// is the empty string).
    pub fn writerow(&mut self, row: &[String]) -> Result<(), PyErr> {
        let only = row.len() == 1;
        let line: Vec<String> = row.iter().map(|f| quote_field(f, only)).collect();
        self.output.write(&format!("{}\r\n", line.join(",")))?;
        Ok(())
    }
}

/// `csv.DictWriter(f, fieldnames)`.
#[derive(Clone)]
pub struct DictWriter {
    writer: Writer,
    pub fieldnames: Vec<String>,
}

impl DictWriter {
    pub fn new(output: TextIO, fieldnames: &[String]) -> DictWriter {
        DictWriter {
            writer: Writer::new(output),
            fieldnames: fieldnames.to_vec(),
        }
    }

    /// `writer.writeheader()`.
    pub fn writeheader(&mut self) -> Result<(), PyErr> {
        let names = self.fieldnames.clone();
        self.writer.writerow(&names)
    }

    /// `writer.writerow(row)`: missing fields are empty; a field not in
    /// `fieldnames` is `ValueError: dict contains fields not in
    /// fieldnames: 'x'`.
    pub fn writerow(&mut self, row: &IndexMap<String, String>) -> Result<(), PyErr> {
        let wrong: Vec<String> = row
            .keys()
            .filter(|k| !self.fieldnames.contains(k))
            .map(|k| repr_str(k))
            .collect();
        if !wrong.is_empty() {
            return Err(PyErr::value_error(format!(
                "dict contains fields not in fieldnames: {}",
                wrong.join(", ")
            )));
        }
        let values: Vec<String> = self
            .fieldnames
            .iter()
            .map(|name| row.get(name).cloned().unwrap_or_default())
            .collect();
        self.writer.writerow(&values)
    }
}

// Classes holding a reader or a writer derive `Debug` for the exception
// type; the name is enough.

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("csv.reader")
    }
}

impl std::fmt::Debug for DictReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("csv.DictReader")
    }
}

impl std::fmt::Debug for Writer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("csv.writer")
    }
}

impl std::fmt::Debug for DictWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("csv.DictWriter")
    }
}
