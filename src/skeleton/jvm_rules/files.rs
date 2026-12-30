//! Programs that read and write files: what the prompt says of the members
//! of the JDK for it, and the files and folders they make.

use crate::ir::{Program, Unsupported};

use super::calls;
use super::decls::Decls;
use super::library;
use super::mode_caps;
use super::source::Token;

/// What a member of the JDK makes on the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Makes {
    File,
    Folder,
}

/// What the front end's table says of the member with `file` and `folder`.
fn makes(member: &str) -> Option<Makes> {
    let (java, name) = library::split(member)?;
    let word = name.split('(').next().unwrap_or(name);
    match (java, word) {
        ("java.io.File", "mkdir" | "mkdirs") => Some(Makes::Folder),
        ("java.nio.file.Files", "createDirectory" | "createDirectories") => Some(Makes::Folder),
        ("java.io.File", "createNewFile") => Some(Makes::File),
        ("java.io.FileOutputStream" | "java.io.FileWriter", "new") => Some(Makes::File),
        ("java.io.PrintWriter", _) => {
            matches!(name, "new(String)" | "new(File)").then_some(Makes::File)
        }
        ("java.nio.file.Files", "createFile" | "newBufferedWriter") => Some(Makes::File),
        ("java.nio.file.Files", "write" | "writeString") => Some(Makes::File),
        _ => None,
    }
}

/// The program makes files or folders and the front end does not say in which
/// code: the caps that `main` hands the runtime come from those places, so the
/// runtime would refuse what the original does.
pub(super) fn outside(program: &Program, decls: &Decls) -> Vec<Unsupported> {
    let caps = mode_caps(program);
    let mut found = Vec::new();
    for member in &program.library_calls {
        let (cap, what) = match makes(member) {
            Some(Makes::File) => (caps.file, "file"),
            Some(Makes::Folder) => (caps.folder, "folder"),
            None => continue,
        };
        if cap != Some(0) {
            continue;
        }
        let reason = format!("a {what} that {member} makes in code the front end does not name");
        let place = program.library_uses.iter().find(|u| u.member == *member);
        let place = place.map(|u| (u.file.as_str(), u.line)).or_else(|| {
            let first = decls.ids().next()?;
            Some((decls[first].file, decls[first].line()))
        });
        if let Some((file, line)) = place {
            found.push(calls::in_file(decls, file, line, reason));
        }
    }
    found
}

/// The members whose function in the runtime has a name that the source does
/// not show, and what the prompt says to a function that uses one.
const FACTS: &[(&[&str], &str)] = &[
    (
        &["java.util.Scanner.new(String)"],
        "`new Scanner(text)` with a `String` is `jvm::Scanner::from_text(text)`.",
    ),
    (
        &["java.util.Scanner.new(File)", "java.util.Scanner.new(Path)"],
        "`new Scanner(file)` with a `File` or a `Path` is `jvm::Scanner::from_file(&file)?`.",
    ),
    (
        &[
            "java.io.InputStream.read(byte[])",
            "java.io.Reader.read(char[])",
        ],
        "`read(there)` with an array is `read_into(&there)?`.",
    ),
    (
        &[
            "java.io.FileInputStream.new(String)",
            "java.io.FileInputStream.new(File)",
        ],
        "`new FileInputStream(name)` is `jvm::FileInputStream::open(name)?`, a `jvm::InputStream`.",
    ),
    (
        &[
            "java.io.FileReader.new(String)",
            "java.io.FileReader.new(File)",
        ],
        "`new FileReader(name)` is `jvm::FileReader::open(name)?`, a `jvm::Reader`.",
    ),
    (
        &["java.io.BufferedReader.new(Reader,int)"],
        "`new BufferedReader(reader, size)` is `jvm::BufferedReader::with_size(reader, size)?`.",
    ),
    (
        &[
            "java.io.FileOutputStream.new(String)",
            "java.io.FileOutputStream.new(File)",
        ],
        "`new FileOutputStream(name)` is `jvm::FileOutputStream::rt_open(name)?`, a `jvm::OutputStream`.",
    ),
    (
        &[
            "java.io.FileOutputStream.new(String,boolean)",
            "java.io.FileOutputStream.new(File,boolean)",
        ],
        "`new FileOutputStream(name, append)` is `jvm::FileOutputStream::rt_open_with(name, append)?`, a `jvm::OutputStream`.",
    ),
    (
        &[
            "java.io.FileWriter.new(String)",
            "java.io.FileWriter.new(File)",
        ],
        "`new FileWriter(name)` is `jvm::FileWriter::rt_open(name)?`, a `jvm::Writer`.",
    ),
    (
        &[
            "java.io.FileWriter.new(String,boolean)",
            "java.io.FileWriter.new(File,boolean)",
        ],
        "`new FileWriter(name, append)` is `jvm::FileWriter::rt_open_with(name, append)?`, a `jvm::Writer`.",
    ),
    (
        &["java.io.BufferedWriter.new(Writer,int)"],
        "`new BufferedWriter(writer, size)` is `jvm::BufferedWriter::with_size(writer, size)?`.",
    ),
    (
        &[
            "java.io.PrintWriter.new(String)",
            "java.io.PrintWriter.new(File)",
        ],
        "`new PrintWriter(name)` with a `String` or a `File` is `jvm::PrintWriter::rt_open(name)?`.",
    ),
    (
        &[
            "java.io.PrintWriter.new(Writer,boolean)",
            "java.io.PrintWriter.new(OutputStream,boolean)",
        ],
        "`new PrintWriter(to, flushes)` is `jvm::PrintWriter::with_flush(to, flushes)`.",
    ),
    (
        &["java.io.OutputStream.write(byte[])"],
        "`write(bytes)` with a `byte[]` is `write_bytes(&bytes)?`.",
    ),
    (
        &[
            "java.io.OutputStream.write(byte[],int,int)",
            "java.io.Writer.write(String,int,int)",
        ],
        "`write(x, from, length)` is `write_part(&x, from, length)?`.",
    ),
    (
        &["java.io.Writer.write(String)"],
        "`write(text)` with a `String` is `write_text(text)`.",
    ),
    (
        &["java.io.Writer.write(char[])"],
        "`write(chars)` with a `char[]` is `write_chars(&chars)`.",
    ),
    (
        &[
            "java.io.PrintWriter.print(char[])",
            "java.io.PrintWriter.println(char[])",
        ],
        "`print` and `println` of a `PrintWriter` with a `char[]` are `print_chars(&chars)` and `println_chars(&chars)`.",
    ),
    (
        &["java.io.PrintWriter.println()"],
        "`println()` of a `PrintWriter` is `println(\"\")`.",
    ),
    (
        &[
            "java.io.PrintWriter.format(String,Object[])",
            "java.io.PrintWriter.format(Locale,String,Object[])",
        ],
        "`format(..)` of a `PrintWriter` is `printf(..)?`.",
    ),
    (
        &[
            "java.io.PrintStream.printf(Locale,String,Object[])",
            "java.io.PrintStream.format(Locale,String,Object[])",
            "java.io.PrintWriter.printf(Locale,String,Object[])",
            "java.io.PrintWriter.format(Locale,String,Object[])",
        ],
        "The `printf` of the runtime takes no `Locale`: `ROOT`, `US` and `ENGLISH` print the same.",
    ),
    (
        &[
            "java.io.File.new(String,String)",
            "java.io.File.new(File,String)",
        ],
        "`new File(parent, child)` is `jvm::File::within(parent, child)`.",
    ),
    (
        &["java.io.File.length()"],
        "`length()` of a `File` is `file_length()`.",
    ),
    (
        &["java.io.File.createNewFile()"],
        "`createNewFile()` is `rt_create_new_file()?`.",
    ),
    (
        &["java.io.File.mkdir()", "java.io.File.mkdirs()"],
        "`mkdir()` and `mkdirs()` are `rt_mkdir()` and `rt_mkdirs()`.",
    ),
    (
        &[
            "java.nio.file.Path.of(String,String[])",
            "java.nio.file.Paths.get(String,String[])",
        ],
        "`Path.of(a, b)` and `Paths.get(a, b)` are `jvm::Path::of(a, &[b.into()])?`, with `&[]` for one name.",
    ),
    (
        &["java.nio.file.Path.resolve(Path)"],
        "`resolve(other)` with a `Path` is `resolve_path(&other)`.",
    ),
    (
        &["java.nio.file.Path.startsWith(Path)"],
        "`startsWith(other)` with a `Path` is `starts_with_path(&other)`.",
    ),
    (
        &["java.nio.file.Path.endsWith(Path)"],
        "`endsWith(other)` with a `Path` is `ends_with_path(&other)`.",
    ),
    (
        &["java.nio.file.Files.write(Path,byte[],OpenOption[])"],
        "`Files.write` with a `byte[]` is `jvm::files::rt_write(&path, &bytes, &[..])?`.",
    ),
    (
        &[
            "java.nio.file.Files.write(Path,Iterable,OpenOption[])",
            "java.nio.file.Files.write(Path,Iterable,Charset,OpenOption[])",
        ],
        "`Files.write` with lines is `jvm::files::rt_write_lines(&path, &lines, &[..])?`.",
    ),
    (
        &[
            "java.nio.file.Files.writeString(Path,CharSequence,OpenOption[])",
            "java.nio.file.Files.writeString(Path,CharSequence,Charset,OpenOption[])",
        ],
        "`Files.writeString` is `jvm::files::rt_write_string(&path, text, &[..])?`.",
    ),
    (
        &[
            "java.nio.file.Files.newBufferedWriter(Path,OpenOption[])",
            "java.nio.file.Files.newBufferedWriter(Path,Charset,OpenOption[])",
        ],
        "`Files.newBufferedWriter` is `jvm::files::rt_new_buffered_writer(&path, &[..])?`.",
    ),
    (
        &["java.nio.file.Files.createFile(Path,FileAttribute[])"],
        "`Files.createFile` is `jvm::files::rt_create_file(&path)?`.",
    ),
    (
        &[
            "java.nio.file.Files.createDirectory(Path,FileAttribute[])",
            "java.nio.file.Files.createDirectories(Path,FileAttribute[])",
        ],
        "`Files.createDirectory` and `Files.createDirectories` are `jvm::files::rt_create_directory(&path)?` and `jvm::files::rt_create_directories(&path)?`.",
    ),
    (
        &[
            "java.nio.file.Files.write(Path,byte[],OpenOption[])",
            "java.nio.file.Files.write(Path,Iterable,OpenOption[])",
            "java.nio.file.Files.write(Path,Iterable,Charset,OpenOption[])",
            "java.nio.file.Files.writeString(Path,CharSequence,OpenOption[])",
            "java.nio.file.Files.writeString(Path,CharSequence,Charset,OpenOption[])",
            "java.nio.file.Files.newBufferedWriter(Path,OpenOption[])",
            "java.nio.file.Files.newBufferedWriter(Path,Charset,OpenOption[])",
        ],
        "What writes with `Files` takes its options as the last argument, `&[]` for none.",
    ),
    (
        &[
            "java.nio.file.StandardOpenOption.READ",
            "java.nio.file.StandardOpenOption.WRITE",
            "java.nio.file.StandardOpenOption.APPEND",
            "java.nio.file.StandardOpenOption.TRUNCATE_EXISTING",
            "java.nio.file.StandardOpenOption.CREATE",
            "java.nio.file.StandardOpenOption.CREATE_NEW",
        ],
        "The options are `Read`, `Write`, `Append`, `TruncateExisting`, `Create` and `CreateNew` of `jvm::StandardOpenOption`.",
    ),
    (
        &["java.nio.charset.StandardCharsets.UTF_8"],
        "No function of the runtime takes a `Charset`: each reads and writes UTF-8.",
    ),
    (
        &[
            "java.nio.file.FileSystemException.new(String,String,String)",
            "java.nio.file.NoSuchFileException.new(String,String,String)",
            "java.nio.file.FileAlreadyExistsException.new(String,String,String)",
            "java.nio.file.AccessDeniedException.new(String,String,String)",
        ],
        "An exception of `java.nio.file` made with `(file, other, reason)` is `jvm::Throwable::for_files(class, file, other, reason)`, with the full name of its class.",
    ),
];

/// What the prompt of a function with these words says about files. `above`
/// is the class of the JDK that the function's own class extends.
pub(super) fn facts(program: &Program, tokens: &[Token], above: Option<&str>) -> Vec<String> {
    let used = |member: &&&str| {
        is_named(tokens, member, above) && program.library_calls.iter().any(|call| call == *member)
    };
    let told = FACTS.iter().filter(|fact| fact.0.iter().any(|m| used(&m)));
    told.map(|fact| fact.1.to_string()).collect()
}

/// Whether `tokens` may use the member: they have its name where a call, a
/// method reference or a constant has it.
fn is_named(tokens: &[Token], member: &str, above: Option<&str>) -> bool {
    let Some((java, name)) = library::split(member) else {
        return false;
    };
    let class = java.rsplit('.').next().unwrap_or(java);
    let before = |i: usize, n: usize| i.checked_sub(n).map_or("", |i| tokens[i].text);
    let after = |i: usize| tokens.get(i + 1).map_or("", |t| t.text);
    let mut words = tokens.iter().enumerate();
    words.any(|(i, t)| match name.split_once('(') {
        Some(("new", _)) => {
            let made = t.is(class) && matches!(after(i), "(" | "::");
            made || t.is("super") && after(i) == "(" && above == Some(java)
        }
        Some((method, _)) => {
            // `Files.write(..)` is not of a writer, `out.write(..)` not of
            // `Files`, `List.of(..)` not of `Path`. After `import static`
            // there is nothing before the name.
            let of_class = matches!(class, "Files" | "Paths") || method == "of";
            let of = match before(i, 1) {
                "." | "::" => before(i, 2),
                _ => class,
            };
            let same = match of {
                "Files" | "Path" | "Paths" => of == class,
                _ => !of_class,
            };
            same && t.is(method) && (after(i) == "(" || before(i, 1) == "::")
        }
        None => t.is(name),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::super::names;
    use super::super::source::tokens;
    use super::*;

    #[test]
    fn what_makes_files_is_what_the_front_end_says() {
        let mut makers = 0;
        for (member, words) in library::allowed() {
            let said = match (words.contains(&"file"), words.contains(&"folder")) {
                (true, false) => Some(Makes::File),
                (false, true) => Some(Makes::Folder),
                (false, false) => None,
                (true, true) => panic!("{member}: {words:?}"),
            };
            assert_eq!(makes(&member), said, "{member}");
            makers += usize::from(said.is_some());
        }
        assert_eq!(makers, 23);
    }

    /// A function that the source names otherwise is told, by the name that the
    /// runtime has for these arguments.
    #[test]
    fn a_name_that_the_source_does_not_show_is_told() {
        let mut told = BTreeSet::new();
        for (member, _) in library::allowed() {
            let facts = FACTS
                .iter()
                .filter(|fact| fact.0.contains(&member.as_str()));
            let facts: Vec<&str> = facts.map(|fact| fact.1).collect();
            let (java, name) = library::split(&member).unwrap();
            let word = name.split('(').next().unwrap();
            let shown = [
                &names::snake(word),
                &names::screaming(word),
                "",
                "to_jstring",
            ];
            let function = library::place(&member).map(|(_, function)| function);
            let hidden = function.filter(|f| !shown.contains(&f.as_str()));
            let ours = ["java.io.", "java.nio.", "java.util.Scanner"];
            // How an exception is made and what `System.out` is have nothing
            // to do with files.
            let elsewhere = |name: &str| {
                java == "java.io.PrintStream" || java.ends_with("Exception") && name != "for_files"
            };
            if ours.iter().any(|of| java.starts_with(of))
                && let Some(name) = &hidden
                && !elsewhere(name)
            {
                assert!(facts.iter().any(|f| f.contains(name)), "{member}: {name}");
            }
            if !facts.is_empty() {
                told.insert(member);
            }
        }
        // None is for a member that the front end does not let through.
        let all: BTreeSet<String> = FACTS
            .iter()
            .flat_map(|f| f.0)
            .map(|m| m.to_string())
            .collect();
        assert_eq!(told, all);
    }

    #[test]
    fn a_member_is_told_where_its_name_can_be_it() {
        let named = |source: &str, member: &str| is_named(&tokens(source, 1), member, None);
        let write = "java.io.Writer.write(String)";
        let lines = "java.nio.file.Files.write(Path,Iterable,OpenOption[])";
        for (source, writer, files) in [
            ("out.write(text);", true, false),
            ("Files.write(path, all);", false, true),
            ("java.nio.file.Files.write(path, all);", false, true),
            // After `import static java.nio.file.Files.write`.
            ("write(path, all);", true, true),
            ("Saver s = out::write;", true, false),
            ("Saver s = Files::write;", false, true),
            ("int write = 1; f(\"write(x)\"); // write(x)", false, false),
        ] {
            assert_eq!(named(source, write), writer, "{source}");
            assert_eq!(named(source, lines), files, "{source}");
        }
        let of = "java.nio.file.Path.of(String,String[])";
        // After `import static java.nio.file.Path.of` nothing is before it.
        for source in [
            "Path.of(a)",
            "java.nio.file.Path.of(a)",
            "of(a)",
            "Path::of",
        ] {
            assert!(named(source, of), "{source}");
        }
        for source in ["List.of(a)", "Optional.of(a)", "Map.of(a, b)", "List::of"] {
            assert!(!named(source, of), "{source}");
        }
        let resolve = "java.nio.file.Path.resolve(Path)";
        assert!(named("a.resolve(b)", resolve) && named("Path::resolve", resolve));
        let made = "java.io.FileReader.new(String)";
        assert!(named("new FileReader(name)", made) && named("FileReader::new", made));
        assert!(!named("FileReader in = null; super(name);", made));
        let lost = "java.nio.file.NoSuchFileException.new(String,String,String)";
        // The class of the constructor extends it, or another one.
        let extends =
            |above: Option<&str>| is_named(&tokens("super(file, null, why);", 1), lost, above);
        assert!(extends(Some("java.nio.file.NoSuchFileException")));
        assert!(!extends(Some("java.nio.file.FileSystemException")) && !extends(None));
        assert!(named(
            "f(CREATE)",
            "java.nio.file.StandardOpenOption.CREATE"
        ));
        assert!(!named(
            "f(CREATE_NEW)",
            "java.nio.file.StandardOpenOption.CREATE"
        ));
    }
}
