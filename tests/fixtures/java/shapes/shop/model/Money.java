package shop.model;

public record Money(long cents) implements Price {
    private static final Money ZERO = new Money(0);

    public Money {
        if (cents < 0) {
            throw new IllegalArgumentException("negative: " + cents);
        }
    }

    Money(String text) {
        this(Long.parseLong(text));
    }

    public static Money zero() {
        return ZERO;
    }
}
