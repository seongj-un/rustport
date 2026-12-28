package shop.model;

public sealed interface Price permits Money, Free {
    long cents();
}
