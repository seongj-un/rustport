//! The part of Python's `csv` module that csvsum uses: `csv.DictReader` with the
//! default "excel" dialect (comma, '"' quotes, doubled quotes, strict=False),
//! following the state machine of CPython's `_csv.c`.

/// `_csv.field_size_limit()` default.
const FIELD_LIMIT: usize = 131_072;

/// A `csv.Error`; the text is `str(exc)`.
#[derive(Debug)]
pub struct CsvError(pub String);

#[derive(Clone, Copy, PartialEq)]
enum State {
    StartRecord,
    StartField,
    InField,
    InQuotedField,
    QuoteInQuotedField,
    EatCrnl,
}

/// Splits text into lines like iterating a file opened with `newline=""`:
/// "\n", "\r\n" and a lone "\r" end a line and stay on it.
fn split_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let end = match bytes[i] {
            b'\n' => Some(i),
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => Some(i + 1),
            b'\r' => Some(i),
            _ => None,
        };
        if let Some(end) = end {
            lines.push(&text[start..=end]);
            start = end + 1;
            i = end;
        }
        i += 1;
    }
    if start < bytes.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// `csv.reader(lines)`.
pub struct Reader<'a> {
    lines: std::vec::IntoIter<&'a str>,
    pub line_num: usize,
    state: State,
    fields: Vec<String>,
    field: String,
    field_len: usize,
}

impl<'a> Reader<'a> {
    pub fn new(text: &'a str) -> Self {
        Reader {
            lines: split_lines(text).into_iter(),
            line_num: 0,
            state: State::StartRecord,
            fields: Vec::new(),
            field: String::new(),
            field_len: 0,
        }
    }

    fn save_field(&mut self) {
        self.fields.push(std::mem::take(&mut self.field));
        self.field_len = 0;
    }

    fn add_char(&mut self, c: char) -> Result<(), CsvError> {
        if self.field_len >= FIELD_LIMIT {
            return Err(CsvError(format!(
                "field larger than field limit ({FIELD_LIMIT})"
            )));
        }
        self.field.push(c);
        self.field_len += 1;
        Ok(())
    }

    /// `parse_process_char`; `None` is the end-of-line marker after each line.
    fn process(&mut self, c: Option<char>) -> Result<(), CsvError> {
        let newline = matches!(c, Some('\n' | '\r'));
        let after_line = if c.is_none() {
            State::StartRecord
        } else {
            State::EatCrnl
        };
        match self.state {
            State::StartRecord => {
                if c.is_none() {
                    // empty line: the record is []
                } else if newline {
                    self.state = State::EatCrnl;
                } else {
                    self.state = State::StartField;
                    return self.process(c);
                }
            }
            State::StartField => match c {
                None | Some('\n' | '\r') => {
                    self.save_field();
                    self.state = after_line;
                }
                Some('"') => self.state = State::InQuotedField,
                Some(',') => self.save_field(),
                Some(c) => {
                    self.add_char(c)?;
                    self.state = State::InField;
                }
            },
            State::InField => match c {
                None | Some('\n' | '\r') => {
                    self.save_field();
                    self.state = after_line;
                }
                Some(',') => {
                    self.save_field();
                    self.state = State::StartField;
                }
                Some(c) => self.add_char(c)?,
            },
            State::InQuotedField => match c {
                None => {}
                Some('"') => self.state = State::QuoteInQuotedField,
                Some(c) => self.add_char(c)?,
            },
            State::QuoteInQuotedField => match c {
                Some('"') => {
                    self.add_char('"')?;
                    self.state = State::InQuotedField;
                }
                Some(',') => {
                    self.save_field();
                    self.state = State::StartField;
                }
                None | Some('\n' | '\r') => {
                    self.save_field();
                    self.state = after_line;
                }
                // strict=False: text after the closing quote joins the field.
                Some(c) => {
                    self.add_char(c)?;
                    self.state = State::InField;
                }
            },
            State::EatCrnl => match c {
                Some('\n' | '\r') => {}
                None => self.state = State::StartRecord,
                Some(_) => {
                    return Err(CsvError(
                        "new-line character seen in unquoted field - do you need to open the file with newline=''?"
                            .to_string(),
                    ));
                }
            },
        }
        Ok(())
    }

    /// `next(reader)`: `Ok(None)` at the end of the input.
    pub fn next_record(&mut self) -> Result<Option<Vec<String>>, CsvError> {
        self.fields.clear();
        self.field.clear();
        self.field_len = 0;
        self.state = State::StartRecord;
        loop {
            let Some(line) = self.lines.next() else {
                if self.field_len != 0 || self.state == State::InQuotedField {
                    // strict=False: an unterminated quote ends the last record.
                    self.save_field();
                    break;
                }
                return Ok(None);
            };
            self.line_num += 1;
            for c in line.chars() {
                self.process(Some(c))?;
            }
            self.process(None)?;
            if self.state == State::StartRecord {
                break;
            }
        }
        Ok(Some(std::mem::take(&mut self.fields)))
    }
}

/// One `DictReader` row: the dict in insertion order (`None` is `restval`)
/// and the `restkey` (None) entry holding extra fields.
pub struct Row {
    pairs: Vec<(String, Option<String>)>,
    rest: Option<Vec<String>>,
}

impl Row {
    fn set(&mut self, key: &str, value: Option<String>) {
        match self.pairs.iter_mut().find(|(k, _)| k == key) {
            Some((_, slot)) => *slot = value,
            None => self.pairs.push((key.to_string(), value)),
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, v)| v.as_deref())
    }

    /// `None in row or None in row.values()`.
    pub fn is_ragged(&self) -> bool {
        self.rest.is_some() || self.pairs.iter().any(|(_, v)| v.is_none())
    }
}

/// `csv.DictReader(handle)` with restkey=None and restval=None.
pub struct DictReader<'a> {
    reader: Reader<'a>,
    fieldnames: Option<Vec<String>>,
    pub line_num: usize,
}

impl<'a> DictReader<'a> {
    pub fn new(text: &'a str) -> Self {
        DictReader {
            reader: Reader::new(text),
            fieldnames: None,
            line_num: 0,
        }
    }

    /// The `fieldnames` property: reads the header row while it is unknown,
    /// and syncs `line_num` with the underlying reader on every access.
    pub fn fieldnames(&mut self) -> Result<Option<Vec<String>>, CsvError> {
        if self.fieldnames.is_none() {
            self.fieldnames = self.reader.next_record()?;
        }
        self.line_num = self.reader.line_num;
        Ok(self.fieldnames.clone())
    }

    /// `next(dict_reader)`, skipping rows that are `[]` (blank lines).
    pub fn next_row(&mut self) -> Result<Option<Row>, CsvError> {
        if self.line_num == 0 {
            self.fieldnames()?;
        }
        let Some(mut record) = self.reader.next_record()? else {
            return Ok(None);
        };
        self.line_num = self.reader.line_num;
        while record.is_empty() {
            match self.reader.next_record()? {
                Some(next) => record = next,
                None => return Ok(None),
            }
        }
        let fieldnames = self.fieldnames()?.unwrap_or_default();
        let mut row = Row {
            pairs: Vec::new(),
            rest: None,
        };
        for (key, value) in fieldnames.iter().zip(&record) {
            row.set(key, Some(value.clone()));
        }
        if record.len() > fieldnames.len() {
            row.rest = Some(record[fieldnames.len()..].to_vec());
        } else {
            for key in &fieldnames[record.len()..] {
                row.set(key, None);
            }
        }
        Ok(Some(row))
    }
}
