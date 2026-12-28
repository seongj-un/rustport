import java.io.IOException;
import java.io.UncheckedIOException;
import java.io.Writer;
import java.util.Collection;

/** Writes one JSON document, value after value, without keeping it. */
final class Json {
    private final Writer out;
    /** Whether the open object or array has a value already. */
    private boolean started;

    Json(Writer out) {
        this.out = out;
    }

    Json open(char bracket) {
        separate();
        raw(bracket == '{' ? "{" : "[");
        started = false;
        return this;
    }

    Json close(char bracket) {
        raw(bracket == '}' ? "}" : "]");
        started = true;
        return this;
    }

    /** The name of the next value. */
    Json key(String name) {
        separate();
        quote(name);
        raw(":");
        started = false;
        return this;
    }

    Json value(String text) {
        separate();
        if (text == null) {
            raw("null");
        } else {
            quote(text);
        }
        started = true;
        return this;
    }

    Json value(long number) {
        return literal(Long.toString(number));
    }

    Json value(boolean truth) {
        return literal(truth ? "true" : "false");
    }

    Json nothing() {
        return literal("null");
    }

    /** A number as it is to stand in the document. */
    Json literal(String text) {
        separate();
        raw(text);
        started = true;
        return this;
    }

    Json field(String name, String text) {
        return key(name).value(text);
    }

    Json field(String name, long number) {
        return key(name).value(number);
    }

    Json field(String name, boolean truth) {
        return key(name).value(truth);
    }

    /** Left out when false, as the fields only one language fills are. */
    Json flag(String name, boolean truth) {
        return truth ? field(name, true) : this;
    }

    /** Left out when null. */
    Json optional(String name, String text) {
        return text == null ? this : field(name, text);
    }

    Json strings(String name, Collection<String> texts) {
        key(name).open('[');
        texts.forEach(this::value);
        return close(']');
    }

    /** Left out when empty. */
    Json optional(String name, Collection<String> texts) {
        return texts.isEmpty() ? this : strings(name, texts);
    }

    private void separate() {
        if (started) {
            raw(",");
        }
    }

    private void quote(String text) {
        StringBuilder quoted = new StringBuilder(text.length() + 2).append('"');
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            switch (c) {
                case '"' -> quoted.append("\\\"");
                case '\\' -> quoted.append("\\\\");
                case '\n' -> quoted.append("\\n");
                case '\r' -> quoted.append("\\r");
                case '\t' -> quoted.append("\\t");
                default -> {
                    if (c < 0x20) {
                        quoted.append(String.format("\\u%04x", (int) c));
                    } else {
                        quoted.append(c);
                    }
                }
            }
        }
        raw(quoted.append('"').toString());
    }

    private void raw(String text) {
        try {
            out.write(text);
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        }
    }
}
