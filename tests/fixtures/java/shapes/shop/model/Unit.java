package shop.model;

public enum Unit {
    PIECE("pc", 1),
    KILO("kg", 1000) {
        @Override
        public int factor(int count) {
            return count * 1000;
        }
    };

    private final String sign;
    final int grams;

    Unit(String sign, int grams) {
        this.sign = sign;
        this.grams = grams;
    }

    public int factor(int count) {
        return count;
    }

    public Price price() {
        return this == PIECE ? new Money(grams) : new Free();
    }

    @Override
    public String toString() {
        return sign;
    }
}
