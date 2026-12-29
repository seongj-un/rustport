package shop.model;

final class Free implements Price {
    @Override
    public long cents() {
        return 0;
    }
}
