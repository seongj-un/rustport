/**
 * The JDK types and members a program may use, as text. What is not here
 * stops the conversion: this is a list of what is known, never of what is
 * refused. An entry says only that the frontend knows what the member does;
 * it does not say that the runtime ({@code crate::jvm}) has it.
 *
 * <p>{@code = <type> <words>} starts a type; the lines after it name its
 * members, separated by {@code ;}. A method is its name and the simple names
 * of its erased parameter types ({@code (*)} for any), {@code new(..)} a
 * constructor, a bare name a field. A member that a supertype lists is not
 * repeated unless its words differ. The IR's {@code library_calls} names a
 * member as the table does: {@code java.util.List.get(int)}.
 *
 * <p>Words of a type: {@code implement} and {@code extend} (the program may),
 * {@code lazy} (holds code that runs later), {@code outside} (its members
 * read or change something outside the program).
 *
 * <p>Words of a member:
 * <ul>
 * <li>{@code null}: the result may be null; {@code holes}: elements of the
 *     array it gives may be null; {@code absent}: a null given to it is not
 *     in the result; {@code nonnull}: it fails on a null argument
 * <li>{@code changes}: fails on an unmodifiable collection; {@code fixed}:
 *     gives one
 * <li>{@code hashed}: gives a collection in the order of its keys' hash
 *     codes; {@code salted}: in an order that differs from run to run
 * <li>{@code equals}, {@code hash}, {@code order}, {@code text}: calls the
 *     {@code equals}, {@code hashCode}, {@code compareTo} or
 *     {@code toString} of what it gets or holds
 * <li>{@code refuses}: gives a collection that may fail on a null key or
 *     element, also when it is only looked for
 * <li>{@code file}, {@code folder}: makes one, with the permission bits 0666 or 0777
 * <li>{@code format}, {@code regex}: its first String is a format or a
 *     pattern, which may be wrong
 * <li>an exception: the unchecked exceptions a call can end in (the checked
 *     ones are in its declaration)
 * </ul>
 */
final class LibraryTable {
    private LibraryTable() {}

    static final String LANG = """
        = java.lang.Object
        new(); equals(Object) equals; hashCode() hash; toString() text; getClass()
        = array
        clone()
        = java.lang.Record
        = java.lang.Enum
        name(); ordinal(); compareTo(Enum) nonnull; equals(Object); toString(); hashCode() hash
        = java.lang.Comparable implement
        compareTo(Object) order
        = java.lang.Iterable implement
        iterator(); forEach(Consumer)
        = java.lang.Runnable implement lazy
        run()
        = java.lang.AutoCloseable implement
        close()
        = java.lang.CharSequence
        length(); charAt(int) IndexOutOfBoundsException; isEmpty(); chars()
        = java.lang.String
        new(); new(String); new(char[]); new(char[],int,int) StringIndexOutOfBoundsException
        length(); isEmpty(); isBlank(); charAt(int) StringIndexOutOfBoundsException
        codePointAt(int) StringIndexOutOfBoundsException; chars(); codePoints(); lines()
        substring(int) StringIndexOutOfBoundsException; substring(int,int) StringIndexOutOfBoundsException
        indexOf(int); indexOf(int,int); indexOf(String); indexOf(String,int)
        lastIndexOf(int); lastIndexOf(int,int); lastIndexOf(String); lastIndexOf(String,int)
        contains(CharSequence); startsWith(String); startsWith(String,int); endsWith(String)
        equals(Object); equalsIgnoreCase(String); compareTo(String); compareToIgnoreCase(String)
        hashCode(); toString(); trim(); strip(); stripLeading(); stripTrailing()
        toUpperCase(); toLowerCase(); toUpperCase(Locale); toLowerCase(Locale)
        concat(String); repeat(int) IllegalArgumentException; replace(char,char); replace(CharSequence,CharSequence)
        replaceAll(String,String) regex; replaceFirst(String,String) regex; matches(String) regex
        split(String) regex; split(String,int) regex; toCharArray(); getBytes(); getBytes(Charset)
        join(CharSequence,CharSequence[]); join(CharSequence,Iterable) text
        format(String,Object[]) format text; format(Locale,String,Object[]) format text; formatted(Object[]) format text
        valueOf(Object) text; valueOf(char[]); valueOf(char); valueOf(int); valueOf(long); valueOf(double); valueOf(float)
        valueOf(boolean); copyValueOf(char[])
        = java.lang.StringBuilder
        new(); new(int) NegativeArraySizeException; new(String); new(CharSequence)
        append(Object) text; append(String); append(CharSequence) text; append(CharSequence,int,int) IndexOutOfBoundsException text
        append(char[]); append(char); append(int); append(long); append(double); append(float); append(boolean)
        appendCodePoint(int) IllegalArgumentException
        insert(int,Object) StringIndexOutOfBoundsException text; insert(int,String) StringIndexOutOfBoundsException
        insert(int,char) StringIndexOutOfBoundsException; insert(int,int) StringIndexOutOfBoundsException
        insert(int,long) StringIndexOutOfBoundsException; insert(int,double) StringIndexOutOfBoundsException
        length(); isEmpty(); charAt(int) StringIndexOutOfBoundsException; setCharAt(int,char) StringIndexOutOfBoundsException
        deleteCharAt(int) StringIndexOutOfBoundsException; delete(int,int) StringIndexOutOfBoundsException
        replace(int,int,String) StringIndexOutOfBoundsException; setLength(int) IndexOutOfBoundsException
        reverse(); indexOf(String); indexOf(String,int); lastIndexOf(String); toString()
        substring(int) StringIndexOutOfBoundsException; substring(int,int) StringIndexOutOfBoundsException
        = java.lang.Number
        intValue(); longValue(); doubleValue(); floatValue(); shortValue(); byteValue(); toString(); hashCode(); equals(Object)
        = java.lang.Integer
        MAX_VALUE; MIN_VALUE; SIZE; BYTES
        parseInt(String) NumberFormatException; parseInt(String,int) NumberFormatException
        valueOf(int); valueOf(String) NumberFormatException; valueOf(String,int) NumberFormatException
        toString(int); toString(int,int); toBinaryString(int); toHexString(int); toOctalString(int)
        compare(int,int); compareTo(Integer); hashCode(int); signum(int); bitCount(int); reverse(int)
        max(int,int); min(int,int); sum(int,int); highestOneBit(int); lowestOneBit(int)
        numberOfLeadingZeros(int); numberOfTrailingZeros(int); rotateLeft(int,int); rotateRight(int,int)
        compareUnsigned(int,int); divideUnsigned(int,int) ArithmeticException; remainderUnsigned(int,int) ArithmeticException
        toUnsignedLong(int); toUnsignedString(int)
        = java.lang.Long
        MAX_VALUE; MIN_VALUE; SIZE; BYTES
        parseLong(String) NumberFormatException; parseLong(String,int) NumberFormatException
        valueOf(long); valueOf(String) NumberFormatException
        toString(long); toString(long,int); toBinaryString(long); toHexString(long); toOctalString(long)
        compare(long,long); compareTo(Long); hashCode(long); signum(long); bitCount(long)
        max(long,long); min(long,long); sum(long,long)
        numberOfLeadingZeros(long); numberOfTrailingZeros(long); rotateLeft(long,int); rotateRight(long,int)
        compareUnsigned(long,long); divideUnsigned(long,long) ArithmeticException; remainderUnsigned(long,long) ArithmeticException
        toUnsignedString(long)
        = java.lang.Short
        MAX_VALUE; MIN_VALUE; parseShort(String) NumberFormatException; valueOf(short); toString(short); compare(short,short)
        compareTo(Short); toUnsignedInt(short)
        = java.lang.Byte
        MAX_VALUE; MIN_VALUE; parseByte(String) NumberFormatException; valueOf(byte); toString(byte); compare(byte,byte)
        compareTo(Byte); toUnsignedInt(byte)
        = java.lang.Double
        MAX_VALUE; MIN_VALUE; NaN; POSITIVE_INFINITY; NEGATIVE_INFINITY
        parseDouble(String) NumberFormatException; valueOf(double); valueOf(String) NumberFormatException; toString(double)
        compare(double,double); compareTo(Double); isNaN(); isNaN(double); isInfinite(); isInfinite(double); isFinite(double)
        doubleToLongBits(double); longBitsToDouble(long); hashCode(double)
        max(double,double); min(double,double); sum(double,double)
        = java.lang.Float
        MAX_VALUE; MIN_VALUE; NaN; POSITIVE_INFINITY; NEGATIVE_INFINITY
        parseFloat(String) NumberFormatException; valueOf(float); valueOf(String) NumberFormatException; toString(float)
        compare(float,float); compareTo(Float); isNaN(); isNaN(float); isInfinite(float); isFinite(float)
        floatToIntBits(float); intBitsToFloat(int); max(float,float); min(float,float); sum(float,float)
        = java.lang.Boolean
        TRUE; FALSE; parseBoolean(String); valueOf(boolean); valueOf(String); toString(); toString(boolean); booleanValue()
        compare(boolean,boolean); compareTo(Boolean); hashCode(); hashCode(boolean); equals(Object)
        = java.lang.Character
        MAX_VALUE; MIN_VALUE; valueOf(char); toString(); toString(char); toString(int) IllegalArgumentException
        charValue(); compare(char,char); compareTo(Character); hashCode(); hashCode(char); equals(Object)
        isDigit(char); isDigit(int); isLetter(char); isLetter(int); isLetterOrDigit(char); isLetterOrDigit(int)
        isAlphabetic(int); isUpperCase(char); isUpperCase(int); isLowerCase(char); isLowerCase(int)
        isWhitespace(char); isWhitespace(int); toUpperCase(char); toUpperCase(int); toLowerCase(char); toLowerCase(int)
        getNumericValue(char); digit(char,int); forDigit(int,int); charCount(int); toChars(int) IllegalArgumentException
        = java.lang.Math
        PI; E; abs(int); abs(long); abs(double); abs(float)
        max(int,int); max(long,long); max(double,double); max(float,float)
        min(int,int); min(long,long); min(double,double); min(float,float)
        pow(double,double); sqrt(double); cbrt(double); floor(double); ceil(double); rint(double); round(double); round(float)
        exp(double); log(double); log10(double); sin(double); cos(double); tan(double); asin(double); acos(double)
        atan(double); atan2(double,double); hypot(double,double); toRadians(double); toDegrees(double); signum(double)
        floorDiv(int,int) ArithmeticException; floorDiv(long,long) ArithmeticException; floorDiv(long,int) ArithmeticException
        floorMod(int,int) ArithmeticException; floorMod(long,long) ArithmeticException; floorMod(long,int) ArithmeticException
        addExact(int,int) ArithmeticException; addExact(long,long) ArithmeticException
        subtractExact(int,int) ArithmeticException; subtractExact(long,long) ArithmeticException
        multiplyExact(int,int) ArithmeticException; multiplyExact(long,long) ArithmeticException
        multiplyExact(long,int) ArithmeticException; negateExact(int) ArithmeticException; negateExact(long) ArithmeticException
        incrementExact(int) ArithmeticException; toIntExact(long) ArithmeticException
        = java.lang.System outside
        out; err; in; exit(int); getenv(String) null; lineSeparator()
        arraycopy(Object,int,Object,int,int) ArrayIndexOutOfBoundsException ArrayStoreException
        = java.lang.Throwable extend
        new(); new(String); new(String,Throwable); new(Throwable) text
        getMessage() null; getLocalizedMessage() null; getCause() null; toString()
        = java.lang.Exception extend
        new(); new(String); new(String,Throwable); new(Throwable) text
        = java.lang.RuntimeException extend
        new(); new(String); new(String,Throwable); new(Throwable) text
        = java.lang.Error extend
        new(); new(String); new(String,Throwable); new(Throwable) text
        = java.lang.AssertionError extend
        new(); new(Object) text; new(String,Throwable)
        = java.lang.IllegalArgumentException extend
        new(); new(String); new(String,Throwable); new(Throwable) text
        = java.lang.IllegalStateException extend
        new(); new(String); new(String,Throwable); new(Throwable) text
        = java.lang.UnsupportedOperationException extend
        new(); new(String); new(String,Throwable); new(Throwable) text
        = java.lang.NumberFormatException extend
        new(); new(String)
        = java.lang.ArithmeticException extend
        new(); new(String)
        = java.lang.IndexOutOfBoundsException extend
        new(); new(String); new(int)
        = java.lang.ArrayIndexOutOfBoundsException extend
        new(); new(String); new(int)
        = java.lang.StringIndexOutOfBoundsException extend
        new(); new(String); new(int)
        = java.lang.NullPointerException extend
        new(); new(String)
        = java.lang.ClassCastException extend
        new(); new(String)
        = java.lang.NegativeArraySizeException extend
        new(); new(String)
        = java.lang.ArrayStoreException extend
        new(); new(String)
        """;

    static final String UTIL = """
        = java.util.Collection
        size(); isEmpty(); contains(Object) equals hash order; containsAll(Collection) equals hash order
        add(Object) changes hash order; addAll(Collection) changes hash order; remove(Object) changes equals hash order
        removeAll(Collection) changes equals hash order; retainAll(Collection) changes equals hash order
        removeIf(Predicate) changes; clear() changes; stream(); toArray(); toArray(Object[]) ArrayStoreException holes
        toArray(IntFunction) ArrayStoreException
        = java.util.List
        add(Object) changes; add(int,Object) changes IndexOutOfBoundsException; addAll(Collection) changes
        addAll(int,Collection) changes IndexOutOfBoundsException; get(int) IndexOutOfBoundsException
        set(int,Object) changes IndexOutOfBoundsException; remove(int) changes IndexOutOfBoundsException
        remove(Object) changes equals; contains(Object) equals; containsAll(Collection) equals
        indexOf(Object) equals; lastIndexOf(Object) equals; subList(int,int) IndexOutOfBoundsException IllegalArgumentException
        sort(Comparator) changes order; replaceAll(UnaryOperator) changes
        getFirst() NoSuchElementException; getLast() NoSuchElementException; reversed()
        addFirst(Object) changes; addLast(Object) changes
        removeFirst() changes NoSuchElementException; removeLast() changes NoSuchElementException
        of(*) fixed nonnull refuses; copyOf(Collection) fixed nonnull refuses
        = java.util.ArrayList
        new(); new(int) IllegalArgumentException; new(Collection)
        = java.util.LinkedList
        new(); new(Collection); add(Object); add(int,Object) IndexOutOfBoundsException; remove() NoSuchElementException
        = java.util.Vector
        = java.util.Stack
        new(); push(Object); pop() EmptyStackException; peek() EmptyStackException; empty(); search(Object) equals
        = java.util.Queue
        offer(Object) order; poll() null order; peek() null; remove() NoSuchElementException order; element() NoSuchElementException
        = java.util.Deque
        push(Object); pop() NoSuchElementException; add(Object); offer(Object); poll() null; remove() NoSuchElementException
        addFirst(Object); addLast(Object); offerFirst(Object); offerLast(Object)
        pollFirst() null; pollLast() null; peekFirst() null; peekLast() null
        removeFirst() NoSuchElementException; removeLast() NoSuchElementException
        getFirst() NoSuchElementException; getLast() NoSuchElementException; descendingIterator()
        = java.util.ArrayDeque
        new() refuses; new(int) refuses; new(Collection) nonnull refuses
        add(Object) nonnull; push(Object) nonnull; offer(Object) nonnull; addFirst(Object) nonnull; addLast(Object) nonnull
        offerFirst(Object) nonnull; offerLast(Object) nonnull
        = java.util.PriorityQueue
        new() refuses; new(int) refuses IllegalArgumentException; new(Comparator) refuses
        new(int,Comparator) refuses IllegalArgumentException; new(Collection) order refuses
        add(Object) nonnull order ClassCastException; offer(Object) nonnull order ClassCastException
        = java.util.Set
        of(*) fixed salted nonnull refuses hash IllegalArgumentException; copyOf(Collection) fixed salted nonnull refuses hash
        = java.util.HashSet
        new() hashed; new(int) hashed IllegalArgumentException; new(int,float) hashed IllegalArgumentException
        new(Collection) hashed hash
        = java.util.LinkedHashSet
        new(); new(int) IllegalArgumentException; new(Collection) hash
        = java.util.SortedSet
        first() NoSuchElementException; last() NoSuchElementException; headSet(Object) order; tailSet(Object) order
        subSet(Object,Object) order IllegalArgumentException
        = java.util.NavigableSet
        floor(Object) null order; ceiling(Object) null order; higher(Object) null order; lower(Object) null order
        pollFirst() null; pollLast() null; descendingSet(); descendingIterator()
        headSet(Object,boolean) order; tailSet(Object,boolean) order
        subSet(Object,boolean,Object,boolean) order IllegalArgumentException
        = java.util.TreeSet
        new() refuses; new(Comparator) refuses; new(Collection) order refuses ClassCastException
        add(Object) order ClassCastException
        = java.util.EnumSet
        noneOf(Class) refuses; allOf(Class) refuses; of(*) nonnull refuses; range(Enum,Enum) nonnull refuses IllegalArgumentException
        copyOf(Collection) refuses IllegalArgumentException; copyOf(EnumSet) refuses
        = java.util.Map
        size(); isEmpty(); get(Object) null hash order; getOrDefault(Object,Object) hash order; containsKey(Object) hash order
        containsValue(Object) equals; put(Object,Object) null changes hash order; putAll(Map) changes hash order
        putIfAbsent(Object,Object) null changes hash order; remove(Object) null changes hash order; clear() changes
        keySet(); values(); entrySet(); forEach(BiConsumer); replaceAll(BiFunction) changes
        merge(Object,Object,BiFunction) null changes hash order; compute(Object,BiFunction) null changes hash order
        computeIfAbsent(Object,Function) changes hash order; computeIfPresent(Object,BiFunction) null changes hash order
        replace(Object,Object) null changes hash order
        of(*) fixed salted nonnull refuses hash IllegalArgumentException
        ofEntries(Entry[]) fixed salted nonnull refuses hash IllegalArgumentException
        copyOf(Map) fixed salted nonnull refuses hash; entry(Object,Object) nonnull
        = java.util.HashMap
        new() hashed; new(int) hashed IllegalArgumentException; new(int,float) hashed IllegalArgumentException
        new(Map) hashed hash
        = java.util.LinkedHashMap
        new(); new(int) IllegalArgumentException; new(int,float) IllegalArgumentException
        new(int,float,boolean) IllegalArgumentException; new(Map) hash
        = java.util.SortedMap
        firstKey() NoSuchElementException; lastKey() NoSuchElementException; headMap(Object) order; tailMap(Object) order
        subMap(Object,Object) order IllegalArgumentException
        = java.util.NavigableMap
        firstEntry() null; lastEntry() null; pollFirstEntry() null; pollLastEntry() null
        floorKey(Object) null order; ceilingKey(Object) null order; higherKey(Object) null order; lowerKey(Object) null order
        floorEntry(Object) null order; ceilingEntry(Object) null order; higherEntry(Object) null order
        lowerEntry(Object) null order; descendingMap(); descendingKeySet(); navigableKeySet()
        headMap(Object,boolean) order; tailMap(Object,boolean) order
        subMap(Object,boolean,Object,boolean) order IllegalArgumentException
        = java.util.TreeMap
        new() refuses; new(Comparator) refuses; new(Map) order refuses ClassCastException
        put(Object,Object) null order ClassCastException
        = java.util.EnumMap
        new(Class) refuses; new(Map) refuses IllegalArgumentException
        = java.util.Map.Entry
        getKey(); getValue(); setValue(Object) changes; comparingByKey(); comparingByValue()
        comparingByKey(Comparator); comparingByValue(Comparator)
        = java.util.AbstractMap.SimpleEntry
        new(Object,Object)
        = java.util.Iterator implement
        hasNext(); next() NoSuchElementException; remove() changes IllegalStateException
        = java.util.Comparator implement lazy
        compare(Object,Object) order; reversed(); thenComparing(Comparator); thenComparing(Function); thenComparing(Function,Comparator)
        thenComparingInt(ToIntFunction); thenComparingLong(ToLongFunction); thenComparingDouble(ToDoubleFunction)
        comparing(Function); comparing(Function,Comparator); comparingInt(ToIntFunction); comparingLong(ToLongFunction)
        comparingDouble(ToDoubleFunction); naturalOrder(); reverseOrder(); nullsFirst(Comparator); nullsLast(Comparator)
        = java.util.Collections
        sort(List) changes order; sort(List,Comparator) changes order; reverse(List) changes
        swap(List,int,int) changes IndexOutOfBoundsException; addAll(Collection,Object[]) changes hash order
        fill(List,Object) changes; shuffle(List,Random) changes; binarySearch(List,Object) order; binarySearch(List,Object,Comparator) order
        max(Collection) order NoSuchElementException; max(Collection,Comparator) order NoSuchElementException
        min(Collection) order NoSuchElementException; min(Collection,Comparator) order NoSuchElementException
        frequency(Collection,Object) equals; disjoint(Collection,Collection) equals hash order
        unmodifiableList(List) fixed; unmodifiableSet(Set) fixed; unmodifiableMap(Map) fixed; unmodifiableCollection(Collection) fixed
        unmodifiableSortedMap(SortedMap) fixed; unmodifiableSortedSet(SortedSet) fixed
        emptyList() fixed; emptySet() fixed; emptyMap() fixed; singletonList(Object) fixed; singleton(Object) fixed
        singletonMap(Object,Object) fixed; nCopies(int,Object) fixed IllegalArgumentException
        reverseOrder(); reverseOrder(Comparator)
        = java.util.Arrays
        asList(Object[]) fixed
        sort(int[]); sort(long[]); sort(double[]); sort(char[]); sort(Object[]) order ClassCastException; sort(Object[],Comparator) order
        sort(int[],int,int) ArrayIndexOutOfBoundsException IllegalArgumentException
        sort(Object[],int,int) order ArrayIndexOutOfBoundsException IllegalArgumentException
        toString(int[]); toString(long[]); toString(double[]); toString(char[]); toString(boolean[]); toString(byte[])
        toString(short[]); toString(float[]); toString(Object[]) text; deepToString(Object[]) text
        fill(int[],int); fill(long[],long); fill(double[],double); fill(char[],char); fill(boolean[],boolean); fill(byte[],byte)
        fill(Object[],Object) ArrayStoreException; fill(int[],int,int,int) ArrayIndexOutOfBoundsException IllegalArgumentException
        fill(char[],int,int,char) ArrayIndexOutOfBoundsException IllegalArgumentException
        copyOf(int[],int) NegativeArraySizeException; copyOf(long[],int) NegativeArraySizeException
        copyOf(double[],int) NegativeArraySizeException; copyOf(char[],int) NegativeArraySizeException
        copyOf(boolean[],int) NegativeArraySizeException; copyOf(byte[],int) NegativeArraySizeException
        copyOf(Object[],int) NegativeArraySizeException holes
        copyOfRange(int[],int,int) ArrayIndexOutOfBoundsException IllegalArgumentException
        copyOfRange(long[],int,int) ArrayIndexOutOfBoundsException IllegalArgumentException
        copyOfRange(double[],int,int) ArrayIndexOutOfBoundsException IllegalArgumentException
        copyOfRange(char[],int,int) ArrayIndexOutOfBoundsException IllegalArgumentException
        copyOfRange(byte[],int,int) ArrayIndexOutOfBoundsException IllegalArgumentException
        copyOfRange(Object[],int,int) ArrayIndexOutOfBoundsException IllegalArgumentException holes
        stream(int[]); stream(long[]); stream(double[]); stream(Object[]); stream(int[],int,int) ArrayIndexOutOfBoundsException
        stream(Object[],int,int) ArrayIndexOutOfBoundsException
        equals(int[],int[]); equals(long[],long[]); equals(double[],double[]); equals(char[],char[]); equals(byte[],byte[])
        equals(boolean[],boolean[]); equals(Object[],Object[]) equals; deepEquals(Object[],Object[]) equals
        hashCode(int[]); hashCode(long[]); hashCode(double[]); hashCode(char[]); hashCode(byte[]); hashCode(Object[]) hash
        setAll(int[],IntUnaryOperator); setAll(long[],IntToLongFunction); setAll(double[],IntToDoubleFunction)
        setAll(Object[],IntFunction); binarySearch(int[],int); binarySearch(long[],long); binarySearch(double[],double)
        binarySearch(char[],char); binarySearch(Object[],Object) order ClassCastException
        = java.util.Objects
        equals(Object,Object) equals; hash(Object[]) hash; hashCode(Object) hash; toString(Object) text; toString(Object,String) text
        requireNonNull(Object) nonnull; requireNonNull(Object,String) nonnull; requireNonNullElse(Object,Object) absent
        isNull(Object); nonNull(Object); compare(Object,Object,Comparator) order
        = java.util.Optional
        of(Object) nonnull; ofNullable(Object) absent; empty(); isPresent(); isEmpty(); get() NoSuchElementException
        orElse(Object); orElseGet(Supplier); orElseThrow() NoSuchElementException; orElseThrow(Supplier)
        ifPresent(Consumer); ifPresentOrElse(Consumer,Runnable); map(Function) absent; filter(Predicate); flatMap(Function)
        or(Supplier); stream()
        = java.util.OptionalInt
        of(int); empty(); isPresent(); isEmpty(); getAsInt() NoSuchElementException; orElse(int); orElseGet(IntSupplier)
        orElseThrow() NoSuchElementException; orElseThrow(Supplier); ifPresent(IntConsumer); toString()
        = java.util.OptionalLong
        of(long); empty(); isPresent(); isEmpty(); getAsLong() NoSuchElementException; orElse(long); orElseThrow() NoSuchElementException
        orElseThrow(Supplier); ifPresent(LongConsumer); toString()
        = java.util.OptionalDouble
        of(double); empty(); isPresent(); isEmpty(); getAsDouble() NoSuchElementException; orElse(double)
        orElseThrow() NoSuchElementException; orElseThrow(Supplier); ifPresent(DoubleConsumer); toString()
        = java.util.IntSummaryStatistics
        getCount(); getSum(); getMin(); getMax(); getAverage(); toString()
        = java.util.LongSummaryStatistics
        getCount(); getSum(); getMin(); getMax(); getAverage(); toString()
        = java.util.DoubleSummaryStatistics
        getCount(); getSum(); getMin(); getMax(); getAverage(); toString()
        = java.util.StringJoiner
        new(CharSequence); new(CharSequence,CharSequence,CharSequence); add(CharSequence); length(); toString()
        = java.util.Random
        new(long); nextInt(); nextInt(int) IllegalArgumentException; nextInt(int,int) IllegalArgumentException
        nextLong(); nextDouble(); nextFloat(); nextBoolean(); nextGaussian(); setSeed(long)
        = java.util.Scanner outside
        new(InputStream); new(InputStream,Charset); new(String); new(File); new(Path)
        hasNext(); hasNextLine(); hasNextInt(); hasNextLong(); hasNextDouble()
        next() NoSuchElementException; nextLine() NoSuchElementException
        nextInt() InputMismatchException NoSuchElementException; nextLong() InputMismatchException NoSuchElementException
        nextDouble() InputMismatchException NoSuchElementException; nextBoolean() InputMismatchException NoSuchElementException
        close()
        = java.util.Locale
        ROOT; US; ENGLISH
        = java.util.NoSuchElementException extend
        new(); new(String); new(String,Throwable); new(Throwable) text
        = java.util.InputMismatchException extend
        new(); new(String)
        = java.util.ConcurrentModificationException extend
        new(); new(String)
        = java.util.EmptyStackException extend
        new()
        = java.util.IllegalFormatException
        """;

    static final String FUNCTION = """
        = java.util.function.Function implement lazy
        apply(Object); andThen(Function); compose(Function); identity()
        = java.util.function.BiFunction implement lazy
        apply(Object,Object); andThen(Function)
        = java.util.function.UnaryOperator implement lazy
        identity()
        = java.util.function.BinaryOperator implement lazy
        minBy(Comparator); maxBy(Comparator)
        = java.util.function.Supplier implement lazy
        get()
        = java.util.function.Consumer implement lazy
        accept(Object); andThen(Consumer)
        = java.util.function.BiConsumer implement lazy
        accept(Object,Object); andThen(BiConsumer)
        = java.util.function.Predicate implement lazy
        test(Object); and(Predicate); or(Predicate); negate(); not(Predicate); isEqual(Object) equals
        = java.util.function.BiPredicate implement lazy
        test(Object,Object); and(BiPredicate); or(BiPredicate); negate()
        = java.util.function.IntFunction implement lazy
        apply(int)
        = java.util.function.LongFunction implement lazy
        apply(long)
        = java.util.function.DoubleFunction implement lazy
        apply(double)
        = java.util.function.ToIntFunction implement lazy
        applyAsInt(Object)
        = java.util.function.ToLongFunction implement lazy
        applyAsLong(Object)
        = java.util.function.ToDoubleFunction implement lazy
        applyAsDouble(Object)
        = java.util.function.ToIntBiFunction implement lazy
        applyAsInt(Object,Object)
        = java.util.function.ToLongBiFunction implement lazy
        applyAsLong(Object,Object)
        = java.util.function.ToDoubleBiFunction implement lazy
        applyAsDouble(Object,Object)
        = java.util.function.IntUnaryOperator implement lazy
        applyAsInt(int); andThen(IntUnaryOperator); compose(IntUnaryOperator); identity()
        = java.util.function.LongUnaryOperator implement lazy
        applyAsLong(long); andThen(LongUnaryOperator); compose(LongUnaryOperator); identity()
        = java.util.function.DoubleUnaryOperator implement lazy
        applyAsDouble(double); andThen(DoubleUnaryOperator); compose(DoubleUnaryOperator); identity()
        = java.util.function.IntBinaryOperator implement lazy
        applyAsInt(int,int)
        = java.util.function.LongBinaryOperator implement lazy
        applyAsLong(long,long)
        = java.util.function.DoubleBinaryOperator implement lazy
        applyAsDouble(double,double)
        = java.util.function.IntPredicate implement lazy
        test(int); and(IntPredicate); or(IntPredicate); negate()
        = java.util.function.LongPredicate implement lazy
        test(long); and(LongPredicate); or(LongPredicate); negate()
        = java.util.function.DoublePredicate implement lazy
        test(double); and(DoublePredicate); or(DoublePredicate); negate()
        = java.util.function.IntConsumer implement lazy
        accept(int); andThen(IntConsumer)
        = java.util.function.LongConsumer implement lazy
        accept(long); andThen(LongConsumer)
        = java.util.function.DoubleConsumer implement lazy
        accept(double); andThen(DoubleConsumer)
        = java.util.function.ObjIntConsumer implement lazy
        accept(Object,int)
        = java.util.function.IntSupplier implement lazy
        getAsInt()
        = java.util.function.LongSupplier implement lazy
        getAsLong()
        = java.util.function.DoubleSupplier implement lazy
        getAsDouble()
        = java.util.function.BooleanSupplier implement lazy
        getAsBoolean()
        = java.util.function.IntToLongFunction implement lazy
        applyAsLong(int)
        = java.util.function.IntToDoubleFunction implement lazy
        applyAsDouble(int)
        = java.util.function.LongToIntFunction implement lazy
        applyAsInt(long)
        = java.util.function.LongToDoubleFunction implement lazy
        applyAsDouble(long)
        = java.util.function.DoubleToIntFunction implement lazy
        applyAsInt(double)
        = java.util.function.DoubleToLongFunction implement lazy
        applyAsLong(double)
        """;

    static final String STREAM = """
        = java.util.stream.Stream lazy
        of(Object); of(Object[]); empty(); concat(Stream,Stream); iterate(Object,UnaryOperator); generate(Supplier)
        iterate(Object,Predicate,UnaryOperator)
        map(Function); filter(Predicate); flatMap(Function); mapToInt(ToIntFunction); mapToLong(ToLongFunction)
        mapToDouble(ToDoubleFunction); peek(Consumer); distinct() equals hash; sorted() order ClassCastException
        sorted(Comparator) order; limit(long) IllegalArgumentException; skip(long) IllegalArgumentException
        takeWhile(Predicate); dropWhile(Predicate)
        forEach(Consumer); forEachOrdered(Consumer); collect(Collector); toList() fixed; toArray(); toArray(IntFunction) ArrayStoreException
        reduce(Object,BinaryOperator); reduce(BinaryOperator); reduce(Object,BiFunction,BinaryOperator); count()
        anyMatch(Predicate); allMatch(Predicate); noneMatch(Predicate); findFirst(); findAny()
        max(Comparator) order; min(Comparator) order; iterator(); close()
        = java.util.stream.IntStream lazy
        range(int,int); rangeClosed(int,int); of(int); of(int[]); empty(); concat(IntStream,IntStream); iterate(int,IntUnaryOperator)
        iterate(int,IntPredicate,IntUnaryOperator); generate(IntSupplier)
        map(IntUnaryOperator); filter(IntPredicate); flatMap(IntFunction); mapToObj(IntFunction); mapToLong(IntToLongFunction)
        mapToDouble(IntToDoubleFunction); asLongStream(); asDoubleStream(); boxed(); peek(IntConsumer); distinct(); sorted()
        limit(long) IllegalArgumentException; skip(long) IllegalArgumentException; takeWhile(IntPredicate); dropWhile(IntPredicate)
        forEach(IntConsumer); toArray(); reduce(int,IntBinaryOperator); reduce(IntBinaryOperator); count(); sum(); average(); min(); max()
        anyMatch(IntPredicate); allMatch(IntPredicate); noneMatch(IntPredicate); findFirst(); findAny(); summaryStatistics()
        = java.util.stream.LongStream lazy
        range(long,long); rangeClosed(long,long); of(long); of(long[]); empty(); iterate(long,LongUnaryOperator)
        iterate(long,LongPredicate,LongUnaryOperator)
        map(LongUnaryOperator); filter(LongPredicate); mapToObj(LongFunction); mapToInt(LongToIntFunction)
        mapToDouble(LongToDoubleFunction); asDoubleStream(); boxed(); distinct(); sorted()
        limit(long) IllegalArgumentException; skip(long) IllegalArgumentException; takeWhile(LongPredicate)
        forEach(LongConsumer); toArray(); reduce(long,LongBinaryOperator); reduce(LongBinaryOperator); count(); sum(); average(); min(); max()
        anyMatch(LongPredicate); allMatch(LongPredicate); noneMatch(LongPredicate); findFirst(); summaryStatistics()
        = java.util.stream.DoubleStream lazy
        of(double); of(double[]); empty(); map(DoubleUnaryOperator); filter(DoublePredicate); mapToObj(DoubleFunction)
        mapToInt(DoubleToIntFunction); mapToLong(DoubleToLongFunction); boxed(); distinct(); sorted()
        limit(long) IllegalArgumentException; skip(long) IllegalArgumentException
        forEach(DoubleConsumer); toArray(); reduce(double,DoubleBinaryOperator); reduce(DoubleBinaryOperator)
        count(); sum(); average(); min(); max()
        anyMatch(DoublePredicate); allMatch(DoublePredicate); noneMatch(DoublePredicate); findFirst(); summaryStatistics()
        = java.util.stream.Collector lazy
        = java.util.stream.Collectors
        toList(); toSet() hashed hash; toUnmodifiableList() fixed nonnull refuses; toUnmodifiableSet() fixed salted nonnull refuses hash
        toCollection(Supplier) hash order; toMap(Function,Function) hashed hash IllegalStateException
        toMap(Function,Function,BinaryOperator) hashed hash; toMap(Function,Function,BinaryOperator,Supplier) hash order
        toUnmodifiableMap(Function,Function) fixed salted nonnull refuses hash IllegalStateException
        groupingBy(Function) hashed hash; groupingBy(Function,Collector) hashed hash; groupingBy(Function,Supplier,Collector) hash order
        partitioningBy(Predicate); partitioningBy(Predicate,Collector)
        joining(); joining(CharSequence); joining(CharSequence,CharSequence,CharSequence)
        counting(); summingInt(ToIntFunction); summingLong(ToLongFunction); summingDouble(ToDoubleFunction)
        averagingInt(ToIntFunction); averagingLong(ToLongFunction); averagingDouble(ToDoubleFunction)
        mapping(Function,Collector); filtering(Predicate,Collector); flatMapping(Function,Collector)
        reducing(Object,BinaryOperator); reducing(BinaryOperator); minBy(Comparator) order; maxBy(Comparator) order
        collectingAndThen(Collector,Function)
        """;

    static final String IO = """
        = java.io.Serializable implement
        = java.io.Closeable implement
        close()
        = java.io.InputStream outside
        read(); read(byte[]); readAllBytes(); close()
        = java.io.FileInputStream outside
        new(String); new(File)
        = java.io.Reader outside
        read(); read(char[]); ready(); close()
        = java.io.InputStreamReader outside
        new(InputStream); new(InputStream,Charset)
        = java.io.FileReader outside
        new(String); new(File)
        = java.io.StringReader
        new(String)
        = java.io.BufferedReader outside
        new(Reader); new(Reader,int) IllegalArgumentException; readLine() null; lines() UncheckedIOException
        = java.io.OutputStream outside
        write(int); write(byte[]); write(byte[],int,int) IndexOutOfBoundsException; flush(); close()
        = java.io.FileOutputStream outside
        new(String) file; new(String,boolean) file; new(File) file; new(File,boolean) file
        = java.io.PrintStream outside
        print(boolean); print(char); print(int); print(long); print(float); print(double); print(char[]); print(String); print(Object) text
        println(); println(boolean); println(char); println(int); println(long); println(float); println(double); println(char[])
        println(String); println(Object) text; printf(String,Object[]) format text; format(String,Object[]) format text
        printf(Locale,String,Object[]) format text; format(Locale,String,Object[]) format text; append(CharSequence) text; append(char)
        write(int); flush(); close()
        = java.io.Writer outside
        write(int); write(String); write(String,int,int) IndexOutOfBoundsException; write(char[]); append(CharSequence) text
        append(char); flush(); close()
        = java.io.OutputStreamWriter outside
        new(OutputStream); new(OutputStream,Charset)
        = java.io.FileWriter outside
        new(String) file; new(String,boolean) file; new(File) file; new(File,boolean) file
        = java.io.StringWriter
        new(); toString()
        = java.io.BufferedWriter outside
        new(Writer); new(Writer,int) IllegalArgumentException; newLine()
        = java.io.PrintWriter outside
        new(Writer); new(Writer,boolean); new(OutputStream); new(OutputStream,boolean); new(String) file; new(File) file
        print(boolean); print(char); print(int); print(long); print(float); print(double); print(char[]); print(String); print(Object) text
        println(); println(boolean); println(char); println(int); println(long); println(float); println(double); println(char[])
        println(String); println(Object) text; printf(String,Object[]) format text; format(String,Object[]) format text
        printf(Locale,String,Object[]) format text; format(Locale,String,Object[]) format text; checkError()
        = java.io.File outside
        new(String); new(String,String); new(File,String); separator; getName(); getPath(); getParent() null; toString(); toPath()
        exists(); isFile(); isDirectory(); length(); mkdir() folder; mkdirs() folder; createNewFile() file
        = java.io.IOException extend
        new(); new(String); new(String,Throwable); new(Throwable) text
        = java.io.FileNotFoundException extend
        new(); new(String)
        = java.io.EOFException extend
        new(); new(String)
        = java.io.UncheckedIOException extend
        new(IOException) text; new(String,IOException)
        = java.nio.charset.Charset
        = java.nio.charset.StandardCharsets
        UTF_8
        = java.nio.file.Path
        of(String,String[]) InvalidPathException; resolve(String) InvalidPathException; resolve(Path); getFileName() null
        getParent() null; normalize(); relativize(Path) IllegalArgumentException; startsWith(String) InvalidPathException; startsWith(Path)
        endsWith(String) InvalidPathException; endsWith(Path); getName(int) IllegalArgumentException; getNameCount(); isAbsolute()
        toFile(); toString(); compareTo(Path); equals(Object); hashCode()
        = java.nio.file.Paths
        get(String,String[]) InvalidPathException
        = java.nio.file.OpenOption
        = java.nio.file.StandardOpenOption
        CREATE; CREATE_NEW; APPEND; TRUNCATE_EXISTING; WRITE; READ
        = java.nio.file.LinkOption
        = java.nio.file.Files outside
        exists(Path,LinkOption[]); notExists(Path,LinkOption[]); isDirectory(Path,LinkOption[]); isRegularFile(Path,LinkOption[])
        size(Path); readString(Path); readString(Path,Charset); readAllLines(Path); readAllLines(Path,Charset); readAllBytes(Path)
        lines(Path) UncheckedIOException; lines(Path,Charset) UncheckedIOException; newBufferedReader(Path)
        newBufferedReader(Path,Charset)
        writeString(Path,CharSequence,OpenOption[]) file IllegalArgumentException
        writeString(Path,CharSequence,Charset,OpenOption[]) file IllegalArgumentException
        write(Path,byte[],OpenOption[]) file IllegalArgumentException; write(Path,Iterable,OpenOption[]) file IllegalArgumentException
        write(Path,Iterable,Charset,OpenOption[]) file IllegalArgumentException
        newBufferedWriter(Path,OpenOption[]) file IllegalArgumentException
        newBufferedWriter(Path,Charset,OpenOption[]) file IllegalArgumentException
        createFile(Path,FileAttribute[]) file; createDirectory(Path,FileAttribute[]) folder; createDirectories(Path,FileAttribute[]) folder
        = java.nio.file.FileSystemException extend
        new(String); new(String,String,String); getFile() null; getReason() null
        = java.nio.file.NoSuchFileException extend
        new(String); new(String,String,String)
        = java.nio.file.FileAlreadyExistsException extend
        new(String); new(String,String,String)
        = java.nio.file.AccessDeniedException extend
        new(String); new(String,String,String)
        = java.nio.file.NotDirectoryException extend
        new(String)
        = java.nio.file.InvalidPathException
        """;

    static final String MATH = """
        = java.math.BigInteger
        ZERO; ONE; TWO; TEN; new(String) NumberFormatException; new(String,int) NumberFormatException; valueOf(long)
        add(BigInteger); subtract(BigInteger); multiply(BigInteger); divide(BigInteger) ArithmeticException
        mod(BigInteger) ArithmeticException; remainder(BigInteger) ArithmeticException; pow(int) ArithmeticException
        modPow(BigInteger,BigInteger) ArithmeticException; modInverse(BigInteger) ArithmeticException; gcd(BigInteger)
        negate(); abs(); signum(); sqrt() ArithmeticException; max(BigInteger); min(BigInteger); compareTo(BigInteger)
        bitLength(); testBit(int) ArithmeticException; shiftLeft(int); shiftRight(int)
        toString(int); intValueExact() ArithmeticException; longValueExact() ArithmeticException
        = java.math.BigDecimal
        ZERO; ONE; TEN; new(String) NumberFormatException; new(int); new(long); new(BigInteger); valueOf(long); valueOf(double) NumberFormatException
        add(BigDecimal); subtract(BigDecimal); multiply(BigDecimal); divide(BigDecimal) ArithmeticException
        divide(BigDecimal,RoundingMode) ArithmeticException; divide(BigDecimal,int,RoundingMode) ArithmeticException
        remainder(BigDecimal) ArithmeticException; pow(int) ArithmeticException; setScale(int) ArithmeticException
        setScale(int,RoundingMode) ArithmeticException; negate(); abs(); signum(); scale(); precision(); max(BigDecimal); min(BigDecimal)
        compareTo(BigDecimal); toPlainString(); stripTrailingZeros(); toBigInteger()
        = java.math.RoundingMode
        UP; DOWN; CEILING; FLOOR; HALF_UP; HALF_DOWN; HALF_EVEN; UNNECESSARY
        """;

    static final String[] ALL = {LANG, UTIL, FUNCTION, STREAM, IO, MATH};
}
