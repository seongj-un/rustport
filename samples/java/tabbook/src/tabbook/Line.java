package tabbook;

/** One order: some of one item at a price each. */
record Line(String item, int quantity, double price) {
    Line {
        if (quantity <= 0) {
            throw new IllegalArgumentException("quantity must be positive: " + quantity);
        }
        if (!(price >= 0) || Double.isInfinite(price)) {
            throw new IllegalArgumentException("bad price: " + price);
        }
    }

    double cost() {
        return quantity * price;
    }
}
