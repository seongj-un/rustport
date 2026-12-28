import com.intellij.psi.tree.IElementType;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.jetbrains.kotlin.ir.IrElement;
import org.jetbrains.kotlin.ir.declarations.IrClass;
import org.jetbrains.kotlin.ir.declarations.IrDeclaration;
import org.jetbrains.kotlin.ir.declarations.IrFile;
import org.jetbrains.kotlin.lexer.KotlinLexer;
import org.jetbrains.kotlin.lexer.KtTokens;

/** One source file: its text as the compiler reads it, and the tree the compiler makes of it. */
final class Unit {
    /** Characters of a line shown beside what is not supported. */
    private static final int EXCERPT = 120;

    /** {@code import shop.Row as Line}; {@code isAll}: {@code import shop.*}. */
    record Import(String name, String alias, boolean isAll) {}

    private record Token(IElementType type, int start, int end) {}

    final String file;
    final String text;
    final IrFile tree;
    /** Where each line starts. */
    private final int[] lines;
    /** Without blanks and comments. */
    private final List<Token> tokens = new ArrayList<>();
    private final int[] starts;

    Unit(String file, String text, IrFile tree) {
        this.file = file;
        this.text = text;
        this.tree = tree;
        this.lines = lines(text);
        KotlinLexer lexer = new KotlinLexer();
        for (lexer.start(text); lexer.getTokenType() != null; lexer.advance()) {
            if (!KtTokens.WHITE_SPACE_OR_COMMENT_BIT_SET.contains(lexer.getTokenType())) {
                tokens.add(new Token(lexer.getTokenType(), lexer.getTokenStart(), lexer.getTokenEnd()));
            }
        }
        this.starts = tokens.stream().mapToInt(Token::start).toArray();
    }

    /** The text with the line ends the compiler turns the others into, and without the mark of its encoding. */
    static String asRead(String text) {
        String plain = text.startsWith("\uFEFF") ? text.substring(1) : text;
        return plain.indexOf('\r') < 0 ? plain : plain.replace("\r\n", "\n").replace('\r', '\n');
    }

    private static int[] lines(String text) {
        int[] all = new int[16];
        int count = 1;
        for (int at = text.indexOf('\n'); at >= 0; at = text.indexOf('\n', at + 1)) {
            if (count == all.length) {
                all = Arrays.copyOf(all, count * 2);
            }
            all[count++] = at + 1;
        }
        return Arrays.copyOf(all, count);
    }

    /** 0 for what is not in the text. */
    int line(int offset) {
        if (offset < 0) {
            return 0;
        }
        int found = Arrays.binarySearch(lines, offset);
        return found >= 0 ? found + 1 : -found - 1;
    }

    int line(IrElement at) {
        return line(at.getStartOffset());
    }

    /** 1-based, in UTF-16 units: a tab is one. */
    int column(int offset) {
        return offset < 0 ? 0 : offset - lines[line(offset) - 1] + 1;
    }

    /** The start of a line without the blanks around it. */
    String excerpt(int line) {
        if (line < 1) {
            return "";
        }
        int from = lines[line - 1];
        while (from < text.length() && (text.charAt(from) == ' ' || text.charAt(from) == '\t')) {
            from++;
        }
        int to = from;
        while (to < text.length() && text.charAt(to) != '\n' && to - from < EXCERPT) {
            to++;
        }
        if (to - from == EXCERPT && Character.isHighSurrogate(text.charAt(to - 1))) {
            to--;
        }
        return text.substring(from, to).stripTrailing();
    }

    /** Whether the element has a place of its own in the text: the compiler gives what it adds none, or the one of what it adds it to. */
    boolean isWritten(IrElement at) {
        return at.getStartOffset() >= 0 && at.getEndOffset() > at.getStartOffset() && at.getEndOffset() <= text.length();
    }

    /** Of an expression: {@code a.b(c)} is all of it, where the compiler's place is that of {@code b(c)}. */
    String text(IrElement at) {
        return isWritten(at) ? text.substring(first(at), last(at)) : "";
    }

    private int first(IrElement at) {
        int[] first = {at.getStartOffset()};
        new Walk() {
            @Override
            public void visitElement(IrElement each) {
                if (isWritten(each)) {
                    first[0] = Math.min(first[0], each.getStartOffset());
                }
                super.visitElement(each);
            }
        }.scan(at);
        // (a + b).c(d)
        int open = 0;
        for (int i = at(first[0]); i < tokens.size() && starts[i] < at.getEndOffset(); i++) {
            open += type(i) == KtTokens.LPAR ? 1 : type(i) == KtTokens.RPAR ? -1 : 0;
            int before = at(first[0]) - 1;
            if (open < 0 && before >= 0 && type(before) == KtTokens.LPAR) {
                first[0] = starts[before];
                open++;
            }
        }
        return first[0];
    }

    /** The end of an expression, with the brackets that close behind it. */
    int last(IrElement at) {
        int open = 0;
        int last = at.getEndOffset();
        for (int i = at(first(at)); i < tokens.size() && (starts[i] < last || open > 0 && type(i) == KtTokens.RPAR); i++) {
            open += type(i) == KtTokens.LPAR ? 1 : type(i) == KtTokens.RPAR ? -1 : 0;
            last = Math.max(last, tokens.get(i).end());
        }
        return last;
    }

    /** The start of a declaration with the modifiers and annotations before it, which the compiler leaves out of some. */
    int start(IrDeclaration at) {
        int start = at.getStartOffset();
        int i = isWritten(at) ? Arrays.binarySearch(starts, start) : -1;
        while (i > 0) {
            int before = before(i);
            if (before < 0) {
                break;
            }
            i = before;
        }
        return i < 0 ? start : starts[i];
    }

    /** The first token of the modifier or annotation that ends before token {@code i}; -1 when there is none. */
    private int before(int i) {
        if (KtTokens.MODIFIER_KEYWORDS.contains(tokens.get(i - 1).type())) {
            return i - 1;
        }
        int at = i - 1;
        if (type(at) == KtTokens.RPAR) {
            int open = 0;
            do {
                open += type(at) == KtTokens.RPAR ? 1 : type(at) == KtTokens.LPAR ? -1 : 0;
                at--;
            } while (open > 0 && at >= 0);
        }
        // @A, @a.b.C and @get:A.
        while (at > 0 && isName(at)) {
            if (type(at - 1) == KtTokens.AT) {
                return at - 1;
            }
            if (type(at - 1) != KtTokens.DOT && type(at - 1) != KtTokens.COLON) {
                return -1;
            }
            at -= 2;
        }
        return -1;
    }

    private IElementType type(int i) {
        return tokens.get(i).type();
    }

    private boolean isName(int i) {
        return type(i) == KtTokens.IDENTIFIER || KtTokens.SOFT_KEYWORDS.contains(type(i));
    }

    /** The end of a declaration without the comma or semicolon behind it. */
    int end(IrDeclaration at) {
        int end = at.getEndOffset();
        while (isWritten(at) && end > at.getStartOffset() && ",; \t\n".indexOf(text.charAt(end - 1)) >= 0) {
            end--;
        }
        return end;
    }

    // The head of the file and of a class, which the compiler's tree does not have.

    private String word(int i) {
        return i < tokens.size() ? text.substring(starts[i], tokens.get(i).end()) : "";
    }

    List<Import> imports() {
        List<Import> all = new ArrayList<>();
        int at = 0;
        while (at < tokens.size()) {
            if (type(at) == KtTokens.AT) {
                at = afterAnnotation(at);
            } else if (word(at).equals("package") || word(at).equals("import")) {
                boolean isImport = word(at).equals("import");
                StringBuilder name = new StringBuilder(plain(++at));
                while (at + 1 < tokens.size() && type(at + 1) == KtTokens.DOT) {
                    at += 2;
                    name.append(type(at) == KtTokens.MUL ? "" : "." + plain(at));
                }
                boolean isAll = type(at++) == KtTokens.MUL;
                String full = name.toString();
                String alias = full.substring(full.lastIndexOf('.') + 1);
                if (isImport && word(at).equals("as")) {
                    alias = plain(at + 1);
                    at += 2;
                }
                if (isImport) {
                    all.add(new Import(full, alias, isAll));
                }
            } else if (type(at) == KtTokens.SEMICOLON) {
                at++;
            } else {
                break;
            }
        }
        return all;
    }

    /** A name without the marks around one that is a keyword. */
    private String plain(int i) {
        String word = word(i);
        return word.startsWith("`") ? word.substring(1, word.length() - 1) : word;
    }

    /** {@code @file:JvmName("Shop")}, {@code @file:[A B]}. */
    private int afterAnnotation(int i) {
        int at = i + 1;
        if (at + 1 < tokens.size() && type(at + 1) == KtTokens.COLON) {
            at += 2;
        }
        if (type(at) == KtTokens.LBRACKET) {
            return at(close(starts[at]));
        }
        while (at + 1 < tokens.size() && type(at + 1) == KtTokens.DOT) {
            at += 2;
        }
        at++;
        return at < tokens.size() && type(at) == KtTokens.LPAR && starts[at] == tokens.get(at - 1).end() ? at(close(starts[at])) : at;
    }

    /** The first token at or after a place. */
    private int at(int offset) {
        int found = Arrays.binarySearch(starts, offset);
        return found >= 0 ? found : -found - 1;
    }

    /** The end of what a bracket at this place opens. */
    int close(int offset) {
        int open = 0;
        for (int i = at(offset); i < tokens.size(); i++) {
            IElementType type = type(i);
            boolean opens = type == KtTokens.LPAR || type == KtTokens.LBRACKET || type == KtTokens.LBRACE || type == KtTokens.LONG_TEMPLATE_ENTRY_START;
            boolean closes = type == KtTokens.RPAR || type == KtTokens.RBRACKET || type == KtTokens.RBRACE || type == KtTokens.LONG_TEMPLATE_ENTRY_END;
            open += opens ? 1 : closes ? -1 : 0;
            if (open == 0) {
                return tokens.get(i).end();
            }
        }
        return text.length();
    }

    /** The parts of the head of a class; -1 for one it does not have. {@code head}: where its body starts, or its end. */
    private record Head(int parameters, int superCall, int superCallEnd, int head) {}

    private final Map<IrClass, Head> heads = new HashMap<>();

    /** Where the parameters of the primary constructor open. */
    int parameters(IrClass type) {
        return head(type).parameters();
    }

    /** The colon before what a class is made from, when it gives the class above arguments. */
    int superCall(IrClass type) {
        return head(type).superCall();
    }

    /** The end of the arguments for the class above. */
    int superCallEnd(IrClass type) {
        return head(type).superCallEnd();
    }

    /** The end of the head: before the body, or the end of the class. */
    int header(IrClass type) {
        return head(type).head();
    }

    private Head head(IrClass type) {
        return heads.computeIfAbsent(type, this::findHead);
    }

    private Head findHead(IrClass type) {
        int end = type.getEndOffset();
        if (!isWritten(type)) {
            return new Head(-1, -1, -1, type.getStartOffset());
        }
        int at = at(start(type));
        while (at < tokens.size() && starts[at] < end) {
            // Annotations and modifiers, then class, interface or object.
            if (type(at) == KtTokens.AT) {
                at = afterAnnotation(at);
            } else if (List.of("class", "interface", "object").contains(word(at))) {
                break;
            } else {
                at++;
            }
        }
        int parameters = -1;
        int colon = -1;
        int last = -1;
        int angle = 0;
        for (at++; at < tokens.size() && starts[at] < end; at++) {
            IElementType each = type(at);
            angle += each == KtTokens.LT ? 1 : each == KtTokens.GT ? -1 : 0;
            if (each == KtTokens.AT) {
                at = afterAnnotation(at) - 1;
            } else if (each == KtTokens.LBRACE) {
                return new Head(parameters, last < 0 ? -1 : colon, last, tokens.get(at - 1).end());
            } else if (each == KtTokens.LPAR && angle == 0) {
                int close = close(starts[at]);
                // class A(..) : B(..), C by D(..)
                if (colon < 0 && parameters < 0) {
                    parameters = starts[at];
                } else if (colon >= 0 && isName(at - 1) || colon >= 0 && type(at - 1) == KtTokens.GT) {
                    last = close;
                }
                at = at(close) - 1;
            } else if (each == KtTokens.COLON && colon < 0) {
                colon = starts[at];
            } else if (word(at).equals("where") && angle == 0 && colon >= 0) {
                angle += Integer.MIN_VALUE / 2;
            }
        }
        return new Head(parameters, last < 0 ? -1 : colon, last, end(type));
    }

    /** {@code private constructor(..)}: the start of what is before the parameters, or of the parameters. */
    int constructorKeyword(int parameters) {
        int i = at(parameters);
        if (i == 0 || !word(i - 1).equals("constructor")) {
            return parameters;
        }
        i--;
        for (int before = i > 0 ? before(i) : -1; before >= 0; before = i > 0 ? before(i) : -1) {
            i = before;
        }
        return starts[i];
    }

    /** The end of the token before {@code offset}, or {@code offset} without one. */
    int endBefore(int offset) {
        int found = Arrays.binarySearch(starts, offset);
        int i = (found >= 0 ? found : -found - 1) - 1;
        return i < 0 ? offset : Math.min(offset, tokens.get(i).end());
    }

    /** The start of the first token of a type at or after {@code offset}; -1 without one before {@code end}. */
    int next(IElementType type, int offset, int end) {
        int found = Arrays.binarySearch(starts, offset);
        int open = 0;
        for (int i = found >= 0 ? found : -found - 1; i < tokens.size() && starts[i] < end; i++) {
            if (open == 0 && type(i) == type) {
                return starts[i];
            }
            open += type(i) == KtTokens.LPAR ? 1 : type(i) == KtTokens.RPAR ? -1 : 0;
        }
        return -1;
    }
}
