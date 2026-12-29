/**
 * The types and functions of Kotlin's own library a program may use, beside
 * those of the JDK in {@link LibraryTable}, with the same words.
 *
 * <p>A function outside of classes is under its package, an extension with
 * its receiver as the first parameter. After a line {@code [Iterable
 * Sequence]} the members have each of these as their first parameter. A result that may be null says so in its type, so there
 * is no word for it.
 *
 * <p>More words of a member:
 * <ul>
 * <li>{@code free}: the order of a collection it gets makes no difference
 *     to what it gives
 * <li>{@code joins}: gives the text of what the first argument holds, not of
 *     the argument itself
 * <li>{@code into}: puts what it gives into its second argument
 * <li>{@code builds}: what the function given to it does to its argument is
 *     what it gives
 * <li>{@code part}: gives another view of the first argument
 * <li>{@code written}: its exceptions are what the call is written for, as
 *     {@code throw} is
 * <li>{@code closes}, {@code catches}: closes its first argument, catches
 *     what the function given to it throws
 * <li>{@code appends}: opens the file to write at its end
 * </ul>
 */
final class KotlinTable {
    private KotlinTable() {}

    private static final String NUMBERS = "byte[] short[] int[] long[] float[] double[]";
    private static final String SORTED = NUMBERS + " char[]";
    private static final String PRIMITIVES = SORTED + " boolean[]";
    private static final String ARRAYS = "Object[] " + PRIMITIVES;

    private static String expanded(String table) {
        return table.replace("{numbers}", NUMBERS).replace("{sorted}", SORTED).replace("{primitives}", PRIMITIVES).replace("{arrays}", ARRAYS);
    }

    static final String KOTLIN = """
        = kotlin.UninitializedPropertyAccessException extend
        new(); new(String); new(String,Throwable); new(Throwable) text
        = kotlin.NotImplementedError extend
        new(String)
        = kotlin.NoWhenBranchMatchedException
        = kotlin.Pair
        new(Object,Object); getFirst(); getSecond(); component1(); component2(); copy(Object,Object)
        toString() text; hashCode() hash; equals(Object) equals
        = kotlin.Triple
        new(Object,Object,Object); getFirst(); getSecond(); getThird(); component1(); component2(); component3(); copy(Object,Object,Object)
        toString() text; hashCode() hash; equals(Object) equals
        = kotlin.Lazy lazy
        getValue(); isInitialized()
        = kotlin.Result
        isSuccess(); isFailure(); getOrNull(); exceptionOrNull(); toString() text; hashCode() hash; equals(Object) equals
        = kotlin.Result.Companion
        success(Object); failure(Throwable)
        = kotlin
        let(Object,Function1); run(Object,Function1); run(Function0); with(Object,Function1); apply(Object,Function1); also(Object,Function1)
        takeIf(Object,Function1); takeUnless(Object,Function1); repeat(int,Function1); to(Object,Object); lazy(Function0)
        require(boolean) written IllegalArgumentException; require(boolean,Function0) written text IllegalArgumentException
        requireNotNull(Object) written IllegalArgumentException; requireNotNull(Object,Function0) written text IllegalArgumentException
        check(boolean) written IllegalStateException; check(boolean,Function0) written text IllegalStateException
        checkNotNull(Object) written IllegalStateException; checkNotNull(Object,Function0) written text IllegalStateException
        error(Object) written text IllegalStateException; TODO() written NotImplementedError; TODO(String) written NotImplementedError
        toString(Object) text; hashCode(Object) hash; plus(String,Object) text; emptyArray(); toList(Pair); toList(Triple)
        arrayOf(Object[]); arrayOfNulls(int) NegativeArraySizeException holes; intArrayOf(int[]); longArrayOf(long[]); doubleArrayOf(double[])
        floatArrayOf(float[]); charArrayOf(char[]); booleanArrayOf(boolean[]); byteArrayOf(byte[]); shortArrayOf(short[])
        runCatching(Function0) catches; runCatching(Object,Function1) catches; getOrThrow(Result) written Throwable
        getOrElse(Result,Function1); getOrDefault(Result,Object); onSuccess(Result,Function1); onFailure(Result,Function1)
        map(Result,Function1); mapCatching(Result,Function1) catches; recover(Result,Function1); fold(Result,Function1,Function1)
        getCode(char); Char(int) IllegalArgumentException; toBits(double); toRawBits(double); toBits(float); toRawBits(float)
        toUInt(int); toUInt(long); toULong(int); toULong(long); toUByte(int); toUByte(byte); toUShort(int)
        [byte short int long]
        countOneBits(); countLeadingZeroBits(); countTrailingZeroBits(); takeHighestOneBit(); takeLowestOneBit()
        [int long]
        rotateLeft(int); rotateRight(int); floorDiv(int) ArithmeticException; floorDiv(long) ArithmeticException; mod(int) ArithmeticException
        mod(long) ArithmeticException; toBigInteger(); toBigDecimal()
        [double float]
        isNaN(); isInfinite(); isFinite(); toBigDecimal() NumberFormatException; mod(double); mod(float)
        [BigInteger]
        plus(BigInteger); minus(BigInteger); times(BigInteger); div(BigInteger) ArithmeticException; rem(BigInteger) ArithmeticException
        unaryMinus(); inc(); dec()
        [BigDecimal]
        plus(BigDecimal); minus(BigDecimal); times(BigDecimal); div(BigDecimal) ArithmeticException; rem(BigDecimal) ArithmeticException
        unaryMinus(); inc(); dec()
        = kotlin.math
        getPI(); getE()
        [UInt]
        min(UInt); max(UInt)
        [ULong]
        min(ULong); max(ULong)
        [double float]
        abs(); getAbsoluteValue(); getSign(); sign(); ceil(); floor(); round(); truncate(); sqrt(); cbrt(); exp(); ln(); log10(); log2()
        sin(); cos(); tan(); asin(); acos(); atan(); roundToInt() IllegalArgumentException; roundToLong() IllegalArgumentException; pow(int)
        [double]
        pow(double); max(double); min(double); atan2(double); hypot(double); log(double)
        [float]
        pow(float); max(float); min(float); atan2(float); hypot(float); log(float)
        [int long]
        abs(); getAbsoluteValue(); getSign()
        [int]
        max(int); min(int)
        [long]
        max(long); min(long)
        = kotlin.system
        exitProcess(int)
        = kotlin.random.Random
        nextInt(); nextInt(int) IllegalArgumentException; nextInt(int,int) IllegalArgumentException; nextLong()
        nextLong(long) IllegalArgumentException; nextLong(long,long) IllegalArgumentException; nextDouble()
        nextDouble(double) IllegalArgumentException; nextDouble(double,double) IllegalArgumentException; nextBoolean(); nextFloat()
        = kotlin.random
        Random(int); Random(long); nextInt(Random,IntRange) IllegalArgumentException; nextLong(Random,LongRange) IllegalArgumentException
        = kotlin.enums.EnumEntries
        """;

    static final String RANGES = """
        = kotlin.ranges.ClosedRange
        getStart(); getEndInclusive(); contains(Comparable) order; isEmpty()
        = kotlin.ranges.ClosedFloatingPointRange
        = kotlin.ranges.OpenEndRange
        getStart(); getEndExclusive(); contains(Comparable) order; isEmpty()
        = kotlin.ranges.IntProgression
        getFirst(); getLast(); getStep(); isEmpty(); iterator(); toString(); hashCode(); equals(Object)
        = kotlin.ranges.LongProgression
        getFirst(); getLast(); getStep(); isEmpty(); iterator(); toString(); hashCode(); equals(Object)
        = kotlin.ranges.CharProgression
        getFirst(); getLast(); getStep(); isEmpty(); iterator(); toString(); hashCode(); equals(Object)
        = kotlin.ranges.IntProgression.Companion
        fromClosedRange(int,int,int) IllegalArgumentException
        = kotlin.ranges.LongProgression.Companion
        fromClosedRange(long,long,long) IllegalArgumentException
        = kotlin.ranges.CharProgression.Companion
        fromClosedRange(char,char,int) IllegalArgumentException
        = kotlin.ranges.IntRange
        new(int,int); contains(int); isEmpty(); toString(); hashCode(); equals(Object)
        = kotlin.ranges.LongRange
        new(long,long); contains(long); isEmpty(); toString(); hashCode(); equals(Object)
        = kotlin.ranges.CharRange
        new(char,char); contains(char); isEmpty(); toString(); hashCode(); equals(Object)
        = kotlin.ranges
        until(int,int); until(int,long); until(long,int); until(long,long); until(char,char)
        downTo(int,int); downTo(int,long); downTo(long,int); downTo(long,long); downTo(char,char)
        step(IntProgression,int) IllegalArgumentException; step(LongProgression,long) IllegalArgumentException
        step(CharProgression,int) IllegalArgumentException; contains(IntRange,Integer); contains(LongRange,Long); contains(CharRange,Character)
        contains(ClosedRange,Object) order; contains(OpenEndRange,Object) order; rangeTo(double,double); rangeTo(float,float); rangeTo(Comparable,Comparable)
        rangeUntil(double,double); rangeUntil(float,float); rangeUntil(Comparable,Comparable)
        contains(IntRange,byte); contains(IntRange,short); contains(IntRange,long); contains(LongRange,byte); contains(LongRange,short); contains(LongRange,int)
        contains(ClosedRange,byte); contains(ClosedRange,short); contains(ClosedRange,int); contains(ClosedRange,long); contains(ClosedRange,float)
        contains(ClosedRange,double)
        [IntProgression LongProgression CharProgression]
        first() NoSuchElementException; last() NoSuchElementException; firstOrNull(); lastOrNull(); reversed()
        [IntRange LongRange CharRange]
        random(Random) NoSuchElementException
        """;

    static final String RANGES_BY_TYPE = """
        = kotlin.ranges
        coerceIn(int,int,int) IllegalArgumentException; coerceIn(long,long,long) IllegalArgumentException
        coerceIn(double,double,double) IllegalArgumentException; coerceIn(float,float,float) IllegalArgumentException
        coerceIn(int,ClosedRange) IllegalArgumentException; coerceIn(long,ClosedRange) IllegalArgumentException
        coerceAtLeast(int,int); coerceAtLeast(long,long); coerceAtLeast(double,double); coerceAtLeast(float,float)
        coerceAtMost(int,int); coerceAtMost(long,long); coerceAtMost(double,double); coerceAtMost(float,float)
        coerceAtLeast(Comparable,Comparable) order; coerceAtMost(Comparable,Comparable) order
        coerceIn(Comparable,Comparable,Comparable) order IllegalArgumentException; coerceIn(Comparable,ClosedRange) order IllegalArgumentException
        """;

    /** Making collections, and what only one kind of them has. */
    static final String COLLECTIONS = """
        = kotlin.collections.IndexedValue
        new(int,Object); getIndex(); getValue(); component1(); component2(); toString() text; hashCode() hash; equals(Object) equals
        = kotlin.collections.Grouping lazy
        = kotlin.collections.ArrayDeque
        new(); new(int) IllegalArgumentException; new(Collection); first() NoSuchElementException; last() NoSuchElementException
        firstOrNull(); lastOrNull(); addFirst(Object); addLast(Object); removeFirst() NoSuchElementException; removeFirstOrNull()
        removeLast() NoSuchElementException; removeLastOrNull()
        = kotlin.collections
        listOf() fixed; listOf(Object) fixed; listOf(Object[]) fixed; listOfNotNull(Object) fixed; listOfNotNull(Object[]); emptyList() fixed
        mutableListOf(); mutableListOf(Object[]); arrayListOf(); arrayListOf(Object[])
        List(int,Function1) IllegalArgumentException; MutableList(int,Function1) IllegalArgumentException
        setOf() fixed; setOf(Object) fixed; setOf(Object[]) hash; setOfNotNull(Object) fixed; setOfNotNull(Object[]) hash; emptySet() fixed
        mutableSetOf(); mutableSetOf(Object[]) hash; linkedSetOf(); linkedSetOf(Object[]) hash; hashSetOf() hashed; hashSetOf(Object[]) hashed hash
        sortedSetOf(Object[]) order refuses; sortedSetOf(Comparator,Object[]) order refuses
        mapOf() fixed; mapOf(Pair) fixed; mapOf(Pair[]) hash; emptyMap() fixed
        mutableMapOf(); mutableMapOf(Pair[]) hash; linkedMapOf(); linkedMapOf(Pair[]) hash; hashMapOf() hashed; hashMapOf(Pair[]) hashed hash
        sortedMapOf(Pair[]) order refuses; sortedMapOf(Comparator,Pair[]) order refuses
        buildList(Function1) builds fixed; buildList(int,Function1) builds fixed IllegalArgumentException
        buildSet(Function1) builds fixed; buildSet(int,Function1) builds fixed IllegalArgumentException
        buildMap(Function1) builds fixed; buildMap(int,Function1) builds fixed IllegalArgumentException
        [Collection]
        getIndices() free; isNotEmpty() free; isNullOrEmpty() free; ifEmpty(Function0); orEmpty(); containsAll(Collection) free equals hash
        addAll(Iterable) changes hash; addAll(Sequence) changes hash; addAll(Object[]) changes hash
        plusAssign(Object) changes hash; plusAssign(Iterable) changes hash; plusAssign(Sequence) changes hash; plusAssign(Object[]) changes hash
        minusAssign(Object) changes equals hash; minusAssign(Iterable) changes equals hash
        minusAssign(Object[]) changes equals hash; minusAssign(Sequence) changes equals hash; removeAll(Object[]) changes equals hash
        removeAll(Sequence) changes equals hash; retainAll(Object[]) changes equals hash; retainAll(Sequence) changes equals hash; plusElement(Object)
        removeAll(Iterable) changes equals hash; removeAll(Collection) changes equals hash
        retainAll(Iterable) changes equals hash; retainAll(Collection) changes equals hash; remove(Object) changes equals hash
        toIntArray(); toLongArray(); toDoubleArray(); toFloatArray(); toCharArray(); toBooleanArray(); toByteArray(); toShortArray(); toTypedArray()
        random(Random) NoSuchElementException; randomOrNull(Random)
        [List]
        getLastIndex(); getOrNull(int); getOrElse(int,Function1); asReversed() part; orEmpty()
        component1() IndexOutOfBoundsException; component2() IndexOutOfBoundsException; component3() IndexOutOfBoundsException
        component4() IndexOutOfBoundsException; component5() IndexOutOfBoundsException
        dropLast(int) IllegalArgumentException; dropLastWhile(Function1); takeLast(int) IllegalArgumentException; takeLastWhile(Function1)
        slice(IntRange) IndexOutOfBoundsException; slice(Iterable) IndexOutOfBoundsException
        foldRight(Object,Function2); foldRightIndexed(Object,Function3); reduceRight(Function2) UnsupportedOperationException; reduceRightOrNull(Function2)
        binarySearch(Comparable,int,int) order IndexOutOfBoundsException IllegalArgumentException
        binarySearch(Object,Comparator,int,int) order IndexOutOfBoundsException IllegalArgumentException
        sort() changes order; sortDescending() changes order; sortBy(Function1) changes order; sortByDescending(Function1) changes order
        sortWith(Comparator) changes order; reverse() changes; shuffle(Random) changes; fill(Object) changes
        removeFirst() changes NoSuchElementException; removeLast() changes NoSuchElementException; removeFirstOrNull() changes; removeLastOrNull() changes
        [Iterable List]
        first() NoSuchElementException; last() NoSuchElementException; firstOrNull(); lastOrNull(); last(Function1) NoSuchElementException
        lastOrNull(Function1); findLast(Function1); elementAt(int) IndexOutOfBoundsException; elementAtOrNull(int); elementAtOrElse(int,Function1)
        single() NoSuchElementException IllegalArgumentException; singleOrNull(); indexOf(Object) equals; lastIndexOf(Object) equals
        indexOfFirst(Function1); indexOfLast(Function1); removeAll(Function1) changes; retainAll(Function1) changes
        [Set]
        plus(Object) hash; plus(Iterable) hash; plus(Object[]) hash; plus(Sequence) hash; minus(Object) hash; minus(Iterable) hash; orEmpty()
        minus(Object[]) hash; minus(Sequence) hash; plusElement(Object) hash; minusElement(Object) hash
        [Map]
        isNotEmpty() free; isNullOrEmpty() free; ifEmpty(Function0); orEmpty(); iterator(); get(Object) free hash; contains(Object) free hash
        containsKey(Object) free hash; containsValue(Object) free equals; getOrElse(Object,Function0) free hash; getOrPut(Object,Function0) free changes hash
        getOrDefault(Object,Object) free hash
        getValue(Object) free hash NoSuchElementException; set(Object,Object) changes hash; remove(Object) free changes hash
        plusAssign(Pair) changes hash; plusAssign(Map) changes hash; plusAssign(Iterable) changes hash; minusAssign(Object) changes hash
        putAll(Iterable) changes hash; putAll(Pair[]) changes hash
        plus(Pair) hash; plus(Map) hash; plus(Iterable) hash; plus(Pair[]) hash; plus(Sequence) hash; minus(Object) hash; minus(Iterable) hash
        minus(Object[]) hash; minus(Sequence) hash; plusAssign(Pair[]) changes hash; plusAssign(Sequence) changes hash
        minusAssign(Iterable) changes hash; minusAssign(Object[]) changes hash; minusAssign(Sequence) changes hash; putAll(Sequence) changes hash
        mapKeysTo(Map,Function1) hash into; mapValuesTo(Map,Function1) hash into; filterTo(Map,Function1) hash into; filterNotTo(Map,Function1) hash into
        maxWith(Comparator) order NoSuchElementException; minWith(Comparator) order NoSuchElementException; onEachIndexed(Function2)
        maxOfWith(Comparator,Function1) order NoSuchElementException; minOfWith(Comparator,Function1) order NoSuchElementException
        firstNotNullOf(Function1) NoSuchElementException; firstNotNullOfOrNull(Function1)
        filter(Function1) hash; filterNot(Function1) hash; filterKeys(Function1) hash; filterValues(Function1) hash
        mapKeys(Function1) hash; mapValues(Function1) hash; toMutableMap() hash; toSortedMap() order refuses
        toSortedMap(Comparator) order refuses; toList(); withDefault(Function1)
        maxBy(Function1) order NoSuchElementException; minBy(Function1) order NoSuchElementException
        maxByOrNull(Function1) order; minByOrNull(Function1) order; maxWithOrNull(Comparator) order; minWithOrNull(Comparator) order
        all(Function1) free; any(Function1) free; none(Function1) free; count(Function1) free; count() free; any() free; none() free
        forEach(Function1); onEach(Function1); map(Function1); mapNotNull(Function1); flatMap(Function1); asIterable(); asSequence()
        mapTo(Collection,Function1) hash into; mapNotNullTo(Collection,Function1) hash into; flatMapTo(Collection,Function1) hash into
        maxOf(Function1) order NoSuchElementException; minOf(Function1) order NoSuchElementException; maxOfOrNull(Function1) order; minOfOrNull(Function1) order
        [Entry]
        component1(); component2(); toPair()
        [Iterator]
        forEach(Function1); withIndex()
        [Iterable Map Sequence Pair[]]
        toMap() hash; toMap(Map) hash into
        [Pair[]]
        unzip()
        [Grouping]
        eachCount() hash; fold(Object,Function2) hash; reduce(Function3) hash
        """;

    /** What an Iterable, an array, a text and a Sequence have alike. */
    private static final String EVERY = """
        all(Function1) free; any(Function1) free; none(Function1) free; count(Function1) free; count() free; any() free; none() free
        forEach(Function1); forEachIndexed(Function2); sumOf(Function1); sumBy(Function1); sumByDouble(Function1)
        fold(Object,Function2); foldIndexed(Object,Function3); reduce(Function2) UnsupportedOperationException; reduceOrNull(Function2)
        reduceIndexed(Function3) UnsupportedOperationException; reduceIndexedOrNull(Function3)
        maxOfWith(Comparator,Function1) order NoSuchElementException; minOfWith(Comparator,Function1) order NoSuchElementException
        maxOfWithOrNull(Comparator,Function1) order; minOfWithOrNull(Comparator,Function1) order
        associateByTo(Map,Function1,Function1) hash into; groupByTo(Map,Function1,Function1) hash into
        maxOf(Function1) order NoSuchElementException; minOf(Function1) order NoSuchElementException; maxOfOrNull(Function1) order; minOfOrNull(Function1) order
        maxBy(Function1) order NoSuchElementException; minBy(Function1) order NoSuchElementException; maxByOrNull(Function1) order; minByOrNull(Function1) order
        maxWith(Comparator) order NoSuchElementException; minWith(Comparator) order NoSuchElementException
        maxWithOrNull(Comparator) order; minWithOrNull(Comparator) order
        find(Function1); findLast(Function1); first(Function1) NoSuchElementException; firstOrNull(Function1); last(Function1) NoSuchElementException
        lastOrNull(Function1); first() NoSuchElementException; last() NoSuchElementException; firstOrNull(); lastOrNull()
        single() NoSuchElementException IllegalArgumentException; single(Function1) NoSuchElementException IllegalArgumentException
        singleOrNull(); singleOrNull(Function1); elementAt(int) IndexOutOfBoundsException; elementAtOrNull(int); elementAtOrElse(int,Function1)
        indexOfFirst(Function1); indexOfLast(Function1)
        associate(Function1) hash; associateBy(Function1) hash; associateBy(Function1,Function1) hash; associateWith(Function1) hash
        associateTo(Map,Function1) hash into; associateByTo(Map,Function1) hash into; associateWithTo(Map,Function1) hash into
        groupBy(Function1) hash; groupBy(Function1,Function1) hash; groupByTo(Map,Function1) hash into
        mapTo(Collection,Function1) hash into; mapIndexedTo(Collection,Function2) hash into
        flatMapTo(Collection,Function1) hash into; toCollection(Collection) hash into
        toList(); toMutableList(); toSet() hash; toHashSet() hashed hash; asIterable(); asSequence(); partition(Function1)
        """;

    /** What gives a list for an Iterable or an array, a Sequence for a Sequence. */
    private static final String STEPS = """
        joinToString(CharSequence,CharSequence,CharSequence,int,CharSequence,Function1) joins text; toMutableSet() hash
        joinTo(Appendable,CharSequence,CharSequence,CharSequence,int,CharSequence,Function1) joins text
        map(Function1); mapIndexed(Function2); flatMap(Function1); filter(Function1); filterNot(Function1); filterIndexed(Function2)
        filterTo(Collection,Function1) hash into; filterNotTo(Collection,Function1) hash into
        take(int) IllegalArgumentException; drop(int) IllegalArgumentException; takeWhile(Function1); dropWhile(Function1)
        sortedBy(Function1) order; sortedByDescending(Function1) order; sortedWith(Comparator) order
        distinct() hash; distinctBy(Function1) hash; withIndex(); onEach(Function1); onEachIndexed(Function2)
        runningFold(Object,Function2); scan(Object,Function2); runningReduce(Function2)
        runningFoldIndexed(Object,Function3); scanIndexed(Object,Function3); runningReduceIndexed(Function3); filterIndexedTo(Collection,Function2) hash into
        """;

    /** The same for what holds objects. */
    private static final String OBJECTS = """
        mapNotNull(Function1); mapIndexedNotNull(Function2); filterNotNull(); filterIsInstance(); groupingBy(Function1)
        firstNotNullOf(Function1) NoSuchElementException; firstNotNullOfOrNull(Function1); mapIndexedNotNullTo(Collection,Function2) hash into
        filterNotNullTo(Collection) hash into; mapNotNullTo(Collection,Function1) hash into; toSortedSet(Comparator) order refuses
        """;

    /** The same for what can be ordered. */
    private static final String ORDERED = """
        sorted() order; sortedDescending() order; max() order NoSuchElementException; min() order NoSuchElementException
        maxOrNull() order; minOrNull() order; toSortedSet() order refuses
        """;

    /** The same for numbers. */
    private static final String ADDED = "sum(); average()\n";

    /** The same, that arrays do not have or have for each kind. */
    private static final String LISTS = """
        contains(Object) free equals hash; indexOf(Object) equals; lastIndexOf(Object) equals
        chunked(int) IllegalArgumentException; chunked(int,Function1) IllegalArgumentException
        windowed(int,int,boolean) IllegalArgumentException; windowed(int,int,boolean,Function1) IllegalArgumentException
        zipWithNext(); zipWithNext(Function2); unzip(); flatten(); requireNoNulls() IllegalArgumentException
        plus(Object); plus(Iterable); plus(Object[]); plus(Sequence); minus(Object) equals; minus(Iterable) equals hash
        minus(Object[]) equals hash; minus(Sequence) equals hash; plusElement(Object); minusElement(Object) equals
        """;

    static final String ITERABLES = "= kotlin.collections\n[Iterable {arrays}]\n" + EVERY + STEPS + "[Iterable Object[]]\n" + OBJECTS
            + "[Iterable {sorted} Comparable[]]\n" + ORDERED + "[Iterable {numbers} Integer[] Long[] Double[]]\n" + ADDED + "[Iterable]\n" + LISTS
            + """
        [Iterable {arrays}]
        reversed(); zip(Iterable); zip(Object[]); zip(Iterable,Function2); zip(Object[],Function2)
        union(Iterable) hash; intersect(Iterable) hash; subtract(Iterable) hash
        [Collection]
        toMutableList(); plus(Object); plus(Iterable); plus(Object[]); plus(Sequence); count() free
        [Iterable]
        shuffled(Random)
        """;

    static final String ARRAY = """
        = kotlin.collections
        [{arrays}]
        isEmpty(); isNotEmpty(); getIndices(); getLastIndex(); getOrNull(int); getOrElse(int,Function1); asList() part
        component1() ArrayIndexOutOfBoundsException; component2() ArrayIndexOutOfBoundsException; component3() ArrayIndexOutOfBoundsException
        component4() ArrayIndexOutOfBoundsException; component5() ArrayIndexOutOfBoundsException
        contentToString() text; contentHashCode() hash; copyOf(); copyOf(int) NegativeArraySizeException holes
        copyOfRange(int,int) IndexOutOfBoundsException IllegalArgumentException; reverse(); reversedArray()
        slice(IntRange) IndexOutOfBoundsException; slice(Iterable) IndexOutOfBoundsException; sliceArray(IntRange) IndexOutOfBoundsException
        takeLast(int) IllegalArgumentException; dropLast(int) IllegalArgumentException; takeLastWhile(Function1); dropLastWhile(Function1)
        foldRight(Object,Function2); random(Random) NoSuchElementException; shuffle(Random); foldRightIndexed(Object,Function3)
        reduceRight(Function2) UnsupportedOperationException; reduceRightOrNull(Function2)
        [Object[]]
        ifEmpty(Function0); requireNoNulls() IllegalArgumentException; copyOf(int,Function1) NegativeArraySizeException; plusElement(Object)
        reverse(int,int) IndexOutOfBoundsException IllegalArgumentException; sliceArray(Collection) IndexOutOfBoundsException
        sort(int,int) order IndexOutOfBoundsException IllegalArgumentException
        sortWith(Comparator,int,int) order IndexOutOfBoundsException IllegalArgumentException
        contains(Object) equals; indexOf(Object) equals; lastIndexOf(Object) equals; contentEquals(Object[]) equals; contentDeepEquals(Object[]) equals
        contentDeepToString() text; contentDeepHashCode() hash; fill(Object,int,int) IndexOutOfBoundsException IllegalArgumentException
        copyInto(Object[],int,int,int) IndexOutOfBoundsException; plus(Object); plus(Object[]); plus(Collection)
        sort() order; sortBy(Function1) order; sortByDescending(Function1) order; sortWith(Comparator) order
        sortedArrayWith(Comparator) order; isNullOrEmpty(); orEmpty()
        [Comparable[]]
        sort() order; sortDescending() order; sortedArray() order; sortedArrayDescending() order
        [Object[][]]
        flatten()
        [{sorted}]
        sort(); sortDescending(); sortedArray(); sortedArrayDescending(); sort(int,int) IndexOutOfBoundsException IllegalArgumentException
        [{primitives}]
        toTypedArray()
        [Integer[]]
        toIntArray()
        [Long[]]
        toLongArray()
        [Double[]]
        toDoubleArray()
        """;

    /** For each kind of number the functions that name it. */
    private static String each(String array) {
        String one = array.substring(0, array.length() - 2);
        return "\n= kotlin.collections\n[" + array + "]\ncontains(" + one + "); indexOf(" + one + "); lastIndexOf(" + one + "); contentEquals(" + array
                + "); fill(" + one + ",int,int) IndexOutOfBoundsException IllegalArgumentException; copyInto(" + array
                + ",int,int,int) IndexOutOfBoundsException; plus(" + one + "); plus(" + array + "); plus(Collection)\nzip(" + array
                + "); zip(" + array + ",Function2)\n";
    }

    static final String SEQUENCES = "= kotlin.sequences.Sequence implement\niterator()\n= kotlin.sequences\n[Sequence]\n" + EVERY + STEPS + OBJECTS + ORDERED + ADDED + LISTS + """
        ifEmpty(Function0); orEmpty(); zip(Sequence); zip(Sequence,Function2); flatMapIndexed(Function2)
        """;

    static final String SEQUENCES_MADE = """
        = kotlin.collections.ByteIterator
        next() NoSuchElementException; nextByte() NoSuchElementException; hasNext()
        = kotlin.collections.CharIterator
        next() NoSuchElementException IndexOutOfBoundsException; nextChar() NoSuchElementException IndexOutOfBoundsException; hasNext()
        = kotlin.collections.ShortIterator
        next() NoSuchElementException; nextShort() NoSuchElementException; hasNext()
        = kotlin.collections.IntIterator
        next() NoSuchElementException; nextInt() NoSuchElementException; hasNext()
        = kotlin.collections.LongIterator
        next() NoSuchElementException; nextLong() NoSuchElementException; hasNext()
        = kotlin.collections.FloatIterator
        next() NoSuchElementException; nextFloat() NoSuchElementException; hasNext()
        = kotlin.collections.DoubleIterator
        next() NoSuchElementException; nextDouble() NoSuchElementException; hasNext()
        = kotlin.collections.BooleanIterator
        next() NoSuchElementException; nextBoolean() NoSuchElementException; hasNext()
        = kotlin.sequences
        sequenceOf(); sequenceOf(Object); sequenceOf(Object[]); emptySequence(); generateSequence(Function0); generateSequence(Object,Function1)
        generateSequence(Function0,Function1); asSequence(Iterator)
        """;

    static final String COMPARISONS = """
        = kotlin.comparisons
        compareBy(Function1) order; compareBy(Function1[]) order; compareByDescending(Function1) order; compareBy(Comparator,Function1) order
        thenBy(Comparator,Function1) order; thenByDescending(Comparator,Function1) order; then(Comparator,Comparator); thenDescending(Comparator,Comparator)
        thenComparator(Comparator,Function2); reversed(Comparator); naturalOrder() order; reverseOrder() order; nullsFirst(); nullsLast()
        nullsFirst(Comparator); nullsLast(Comparator); compareValues(Comparable,Comparable) order
        compareValuesBy(Object,Object,Function1) order; compareValuesBy(Object,Object,Function1[]) order
        maxOf(Comparable,Comparable) order; minOf(Comparable,Comparable) order; maxOf(Comparable,Comparable,Comparable) order
        minOf(Comparable,Comparable,Comparable) order; maxOf(Comparable,Comparable[]) order; minOf(Comparable,Comparable[]) order
        maxOf(Object,Object,Comparator) order; minOf(Object,Object,Comparator) order; maxOf(Object,Object,Object,Comparator) order
        minOf(Object,Object,Object,Comparator) order; maxOf(Object,Object[],Comparator) order; minOf(Object,Object[],Comparator) order
        compareByDescending(Comparator,Function1) order; compareValuesBy(Object,Object,Comparator,Function1) order
        thenBy(Comparator,Comparator,Function1) order; thenByDescending(Comparator,Comparator,Function1) order
        maxOf(float,float,float); minOf(float,float,float); maxOf(float,float[]); minOf(float,float[]); maxOf(short,short); minOf(short,short)
        maxOf(byte,byte); minOf(byte,byte)
        maxOf(int,int); maxOf(long,long); maxOf(double,double); maxOf(float,float); minOf(int,int); minOf(long,long); minOf(double,double)
        minOf(float,float); maxOf(int,int,int); maxOf(long,long,long); maxOf(double,double,double); minOf(int,int,int); minOf(long,long,long)
        minOf(double,double,double); maxOf(int,int[]); minOf(int,int[]); maxOf(long,long[]); minOf(long,long[]); maxOf(double,double[])
        minOf(double,double[]); maxOf(UInt,UInt); minOf(UInt,UInt); maxOf(ULong,ULong); minOf(ULong,ULong)
        """;

    static final String TEXT = "= kotlin.text\n[CharSequence]\n" + EVERY + """
        map(Function1); mapIndexed(Function2); mapNotNull(Function1); flatMap(Function1); filter(Function1); filterNot(Function1); filterIndexed(Function2)
        groupingBy(Function1); isBlank(); isNotBlank(); isEmpty(); isNotEmpty(); isNullOrEmpty(); isNullOrBlank(); getLastIndex(); getIndices(); iterator(); lines(); lineSequence()
        getOrNull(int); getOrElse(int,Function1); ifEmpty(Function0); ifBlank(Function0); withIndex(); zip(CharSequence); zip(CharSequence,Function2)
        zipWithNext(); zipWithNext(Function2); chunked(int) IllegalArgumentException; chunked(int,Function1) IllegalArgumentException
        windowed(int,int,boolean) IllegalArgumentException; windowed(int,int,boolean,Function1) IllegalArgumentException
        contains(CharSequence,boolean); contains(char,boolean); contains(Regex); startsWith(CharSequence,boolean); startsWith(char,boolean)
        endsWith(CharSequence,boolean); endsWith(char,boolean); indexOf(char,int,boolean); indexOf(String,int,boolean); indexOfAny(char[],int,boolean)
        lastIndexOf(char,int,boolean); lastIndexOf(String,int,boolean); split(String[],boolean,int) IllegalArgumentException
        split(char[],boolean,int) IllegalArgumentException; split(Regex,int) IllegalArgumentException; splitToSequence(String[],boolean,int) IllegalArgumentException
        splitToSequence(char[],boolean,int) IllegalArgumentException; matches(Regex); replace(Regex,String) IndexOutOfBoundsException IllegalArgumentException
        replace(Regex,Function1); replaceFirst(Regex,String) IndexOutOfBoundsException IllegalArgumentException; repeat(int) IllegalArgumentException
        substring(int,int) StringIndexOutOfBoundsException; substring(IntRange) StringIndexOutOfBoundsException; subSequence(IntRange) StringIndexOutOfBoundsException
        trim(); trimStart(); trimEnd(); reversed(); max() NoSuchElementException; min() NoSuchElementException; maxOrNull(); minOrNull()
        take(int) IllegalArgumentException; drop(int) IllegalArgumentException; removePrefix(CharSequence); removeSuffix(CharSequence)
        toSortedSet(); padStart(int,char) IllegalArgumentException; padEnd(int,char) IllegalArgumentException
        commonPrefixWith(CharSequence,boolean); commonSuffixWith(CharSequence,boolean); foldRight(Object,Function2)
        foldRightIndexed(Object,Function3); reduceRight(Function2) UnsupportedOperationException; reduceRightOrNull(Function2)
        runningFold(Object,Function2); scan(Object,Function2); runningReduce(Function2); onEach(Function1); onEachIndexed(Function2)
        mapIndexedNotNull(Function2); firstNotNullOf(Function1) NoSuchElementException; firstNotNullOfOrNull(Function1)
        takeLast(int) IllegalArgumentException; dropLast(int) IllegalArgumentException; takeWhile(Function1); dropWhile(Function1)
        takeLastWhile(Function1); dropLastWhile(Function1); slice(IntRange) StringIndexOutOfBoundsException; slice(Iterable) StringIndexOutOfBoundsException
        trim(char[]); trimStart(char[]); trimEnd(char[]); trim(Function1); trimStart(Function1); trimEnd(Function1)
        indexOfAny(Collection,int,boolean); lastIndexOfAny(Collection,int,boolean); lastIndexOfAny(char[],int,boolean); startsWith(CharSequence,int,boolean)
        chunkedSequence(int) IllegalArgumentException; chunkedSequence(int,Function1) IllegalArgumentException
        windowedSequence(int,int,boolean) IllegalArgumentException; windowedSequence(int,int,boolean,Function1) IllegalArgumentException
        splitToSequence(Regex,int) IllegalArgumentException; regionMatches(int,CharSequence,int,int,boolean); hasSurrogatePairAt(int)
        removeRange(int,int) IndexOutOfBoundsException; removeRange(IntRange) IndexOutOfBoundsException
        contentEquals(CharSequence); contentEquals(CharSequence,boolean); removeSurrounding(CharSequence); removeSurrounding(CharSequence,CharSequence)
        [String]
        substring(int,int) StringIndexOutOfBoundsException; substring(IntRange) StringIndexOutOfBoundsException; slice(Iterable) StringIndexOutOfBoundsException
        toCharArray(int,int) IndexOutOfBoundsException IllegalArgumentException; regionMatches(int,String,int,int,boolean)
        toByte(int) NumberFormatException IllegalArgumentException; toShort(int) NumberFormatException IllegalArgumentException
        toByteOrNull(int) IllegalArgumentException; toShortOrNull(int) IllegalArgumentException
        toBigInteger(int) NumberFormatException IllegalArgumentException; toBigIntegerOrNull(int) IllegalArgumentException
        toUInt(int) NumberFormatException IllegalArgumentException; toULong(int) NumberFormatException IllegalArgumentException
        toUIntOrNull(int) IllegalArgumentException; toULongOrNull(int) IllegalArgumentException; toUByte() NumberFormatException; toUShort() NumberFormatException
        codePointAt(int) StringIndexOutOfBoundsException; codePointCount(int,int) IndexOutOfBoundsException; toRegex(Set) regex
        replaceAfter(char,String,String); replaceAfter(String,String,String); replaceBefore(char,String,String); replaceBefore(String,String,String)
        replaceAfterLast(char,String,String); replaceAfterLast(String,String,String); replaceBeforeLast(char,String,String); replaceBeforeLast(String,String,String)
        contentEquals(CharSequence); equals(String,boolean); compareTo(String,boolean); orEmpty(); lowercase(); uppercase(); lowercase(Locale)
        uppercase(Locale); toInt() NumberFormatException; toInt(int) NumberFormatException IllegalArgumentException; toIntOrNull(); toIntOrNull(int) IllegalArgumentException
        toLong() NumberFormatException; toLong(int) NumberFormatException IllegalArgumentException; toLongOrNull(); toLongOrNull(int) IllegalArgumentException
        toDouble() NumberFormatException; toDoubleOrNull(); toFloat() NumberFormatException; toFloatOrNull(); toShort() NumberFormatException; toShortOrNull()
        toByte() NumberFormatException; toByteOrNull(); toBoolean(); toBooleanStrict() IllegalArgumentException; toBooleanStrictOrNull()
        toBigInteger() NumberFormatException; toBigIntegerOrNull(); toBigDecimal() NumberFormatException; toBigDecimalOrNull()
        toUInt() NumberFormatException; toUIntOrNull(); toULong() NumberFormatException; toULongOrNull()
        toCharArray(); toByteArray(Charset); encodeToByteArray(); toRegex() regex; toRegex(RegexOption) regex
        format(Object[]) format text; format(Locale,Object[]) format text
        padStart(int,char) IllegalArgumentException; padEnd(int,char) IllegalArgumentException; substring(int) StringIndexOutOfBoundsException
        substringBefore(char,String); substringBefore(String,String); substringAfter(char,String); substringAfter(String,String)
        substringBeforeLast(char,String); substringBeforeLast(String,String); substringAfterLast(char,String); substringAfterLast(String,String)
        removePrefix(CharSequence); removeSuffix(CharSequence); removeSurrounding(CharSequence); removeSurrounding(CharSequence,CharSequence)
        removeRange(int,int) IndexOutOfBoundsException; removeRange(IntRange) IndexOutOfBoundsException
        replaceRange(int,int,CharSequence) IndexOutOfBoundsException; replaceRange(IntRange,CharSequence) IndexOutOfBoundsException
        replace(char,char,boolean); replace(String,String,boolean); replaceFirst(char,char,boolean); replaceFirst(String,String,boolean)
        startsWith(String,boolean); startsWith(String,int,boolean); endsWith(String,boolean)
        take(int) IllegalArgumentException; drop(int) IllegalArgumentException; takeLast(int) IllegalArgumentException; dropLast(int) IllegalArgumentException
        takeWhile(Function1); dropWhile(Function1); takeLastWhile(Function1); dropLastWhile(Function1); filter(Function1); filterNot(Function1); filterIndexed(Function2)
        partition(Function1); slice(IntRange) StringIndexOutOfBoundsException; reversed()
        trim(); trimStart(); trimEnd(); trim(char[]); trimStart(char[]); trimEnd(char[]); trim(Function1); trimStart(Function1); trimEnd(Function1)
        trimIndent(); trimMargin(String) IllegalArgumentException; prependIndent(String); replaceIndent(String); capitalize(); decapitalize(); replaceFirstChar(Function1)
        [char]
        isDigit(); isLetter(); isLetterOrDigit(); isWhitespace(); isUpperCase(); isLowerCase(); uppercaseChar(); lowercaseChar(); uppercase(); lowercase()
        titlecase(); titlecaseChar(); digitToInt() IllegalArgumentException; digitToIntOrNull(); digitToInt(int) IllegalArgumentException
        digitToIntOrNull(int) IllegalArgumentException; equals(char,boolean); plus(String); isISOControl(); isSurrogate(); isHighSurrogate(); isLowSurrogate()
        isTitleCase(); isDefined()
        """;

    static final String TEXT_MADE = """
        = kotlin.text
        format(StringCompanionObject,String,Object[]) format text; format(StringCompanionObject,Locale,String,Object[]) format text
        getCASE_INSENSITIVE_ORDER(StringCompanionObject); digitToChar(int) IllegalArgumentException; digitToChar(int,int) IllegalArgumentException
        toString(int,int) IllegalArgumentException; toString(long,int) IllegalArgumentException; buildString(Function1); buildString(int,Function1) NegativeArraySizeException
        concatToString(char[]); concatToString(char[],int,int) IndexOutOfBoundsException IllegalArgumentException; String(char[]); decodeToString(byte[])
        String(byte[],Charset); String(char[],int,int) StringIndexOutOfBoundsException; String(byte[]); String(StringBuilder)
        toString(byte,int) IllegalArgumentException; toString(short,int) IllegalArgumentException; toString(UInt,int) IllegalArgumentException
        toString(ULong,int) IllegalArgumentException; toString(UByte,int) IllegalArgumentException; toString(UShort,int) IllegalArgumentException
        [StringBuilder]
        append(byte); append(short); appendLine(byte); appendLine(short); appendLine(char[]); insert(int,byte) StringIndexOutOfBoundsException
        insert(int,short) StringIndexOutOfBoundsException; appendRange(CharSequence,int,int) IndexOutOfBoundsException
        insertRange(int,CharSequence,int,int) IndexOutOfBoundsException; setRange(int,int,String) StringIndexOutOfBoundsException
        appendLine(); appendLine(String); appendLine(CharSequence) text; appendLine(Object) text; appendLine(char); appendLine(int); appendLine(long)
        appendLine(double); appendLine(float); appendLine(boolean); append(String[]); append(Object[]) text; clear(); set(int,char) StringIndexOutOfBoundsException
        deleteAt(int) StringIndexOutOfBoundsException; deleteRange(int,int) StringIndexOutOfBoundsException
        = kotlin.text.RegexOption
        IGNORE_CASE; MULTILINE; DOT_MATCHES_ALL
        = kotlin.text.Regex
        new(String) regex; new(String,RegexOption) regex; getPattern(); matches(CharSequence); containsMatchIn(CharSequence); matchEntire(CharSequence)
        find(CharSequence,int) IndexOutOfBoundsException; findAll(CharSequence,int) IndexOutOfBoundsException
        replace(CharSequence,String) IndexOutOfBoundsException IllegalArgumentException; replace(CharSequence,Function1)
        replaceFirst(CharSequence,String) IndexOutOfBoundsException IllegalArgumentException; split(CharSequence,int) IllegalArgumentException; toString()
        = kotlin.text.Regex.Companion
        escape(String)
        = kotlin.text.MatchResult
        getValue(); getRange(); getGroupValues(); getGroups(); getDestructured(); next()
        = kotlin.text.MatchResult.Destructured
        component1(); component2() IndexOutOfBoundsException; component3() IndexOutOfBoundsException; component4() IndexOutOfBoundsException
        component5() IndexOutOfBoundsException; component6() IndexOutOfBoundsException; toList()
        = kotlin.text.MatchGroup
        getValue(); getRange()
        = kotlin.text.MatchGroupCollection
        get(int) IndexOutOfBoundsException
        = kotlin.text.Charsets
        UTF_8; US_ASCII; ISO_8859_1; UTF_16; getUTF_8(); getUS_ASCII(); getISO_8859_1(); getUTF_16()
        """;

    static final String IO = """
        = kotlin.io.ReadAfterEOFException extend
        = kotlin.io.FileAlreadyExistsException
        = kotlin.io
        println(); print(Object) text; println(Object) text; readLine(); readln() ReadAfterEOFException; readlnOrNull()
        use(Closeable,Function1) closes; lineSequence(BufferedReader); readText(Reader) IOException; readLines(Reader) IOException
        forEachLine(Reader,Function1) IOException; useLines(Reader,Function1) IOException; buffered(Reader,int); buffered(Writer,int)
        reader(String); bufferedReader(InputStream,Charset); reader(InputStream,Charset); bufferedWriter(OutputStream,Charset); writer(OutputStream,Charset)
        [boolean char byte short int long float double char[]]
        print(); println()
        [File]
        getExtension(); getNameWithoutExtension(); resolve(String); resolve(File); readText(Charset) IOException; readLines(Charset) IOException
        readBytes() IOException; forEachLine(Charset,Function1) IOException; useLines(Charset,Function1) IOException
        bufferedReader(Charset,int) IOException; reader(Charset) IOException; inputStream() IOException
        writeText(String,Charset) file IOException; appendText(String,Charset) file appends IOException; writeBytes(byte[]) file IOException
        appendBytes(byte[]) file appends IOException; bufferedWriter(Charset,int) file IOException; printWriter(Charset) file IOException
        writer(Charset) file IOException; outputStream() file IOException
        = kotlin
        use(AutoCloseable,Function1) closes
        """;

    /** What the language does with signed numbers is in no list; an unsigned one has members, since a program must say that it needs them. */
    private static String unsigned() {
        StringBuilder all = new StringBuilder();
        for (String each : new String[] {"UByte", "UShort", "UInt", "ULong"}) {
            all.append("= kotlin.").append(each).append("\ntoString(); hashCode(); equals(Object); toByte(); toShort(); toInt(); toLong()\n")
                    .append("toUByte(); toUShort(); toUInt(); toULong(); toFloat(); toDouble(); inc(); dec(); inv()\nand(").append(each).append("); or(")
                    .append(each).append("); xor(").append(each).append(")\n").append(each.equals("UInt") || each.equals("ULong") ? "shl(int); shr(int)\n" : "");
            for (String other : new String[] {"UByte", "UShort", "UInt", "ULong"}) {
                all.append("plus(+); minus(+); times(+); compareTo(+); div(+) ArithmeticException; rem(+) ArithmeticException\n".replace("+", other));
            }
        }
        return all.toString();
    }

    static final String[] ALL = {KOTLIN, unsigned(), RANGES, RANGES_BY_TYPE, COLLECTIONS, expanded(ITERABLES), expanded(ARRAY), each("int[]") + each("long[]")
            + each("double[]") + each("float[]") + each("char[]") + each("boolean[]") + each("byte[]") + each("short[]"), SEQUENCES, SEQUENCES_MADE,
        COMPARISONS, TEXT, TEXT_MADE, IO};
}
