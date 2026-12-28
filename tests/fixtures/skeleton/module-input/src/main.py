"""A small converter whose top-level code asks (issue #294)."""


class Person:
    def __init__(self, name: str, age: int) -> None:
        self.name = name
        self.age = age
        self.answers = 0

    def answered(self) -> None:
        self.answers += 1


def miles_to_km(miles: float) -> float:
    return miles / 0.621371


def km_to_miles(km: float) -> float:
    return km * 0.621371


def greet() -> None:
    print(f"Hello, {name} ({age})")


print("Unit Converter")
name = input("Name: ")
age = int(input("Age: "))
greet()
person = Person(name, age)
print("1. Kilometers to Miles")
print("2. Miles to Kilometers")
choice = input("Choose conversion (1-2): ").strip()

try:
    if choice == "1":
        km = float(input("Enter Kilometers: "))
        person.answered()
        print(f"{km} km = {km_to_miles(km):.2f} miles")
    elif choice == "2":
        miles = float(input("Enter Miles: "))
        person.answered()
        print(f"{miles} miles = {miles_to_km(miles):.2f} km")
    else:
        print("Invalid choice")
except ValueError:
    print("Please enter a valid number")

if __name__ == "__main__":
    print(f"{person.name}: {person.answers} ({choice})")
