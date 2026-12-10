// Package stock keeps the quantity and cost of each item from movements.
package stock

import (
	"errors"
	"fmt"
	"sort"
	"strconv"
	"strings"
)

// Op is IN (units at a price), OUT (at average cost) or ADJ (a count).
type Op int

const (
	In Op = iota
	Out
	Adjust
)

func (o Op) String() string {
	switch o {
	case In:
		return "IN"
	case Out:
		return "OUT"
	}
	return "ADJ"
}

var (
	ErrInsufficient = errors.New("insufficient stock")
	ErrUnknownOp    = errors.New("unknown operation")
)

type Movement struct {
	Op    Op
	Item  string
	Qty   int
	Price float64
}

// LineError ties a problem to the line it came from.
type LineError struct {
	Source string
	Line   int
	Err    error
}

func (e *LineError) Error() string {
	return fmt.Sprintf("%s:%d: %v", e.Source, e.Line, e.Err)
}

func (e *LineError) Unwrap() error { return e.Err }

// ParseLine reads "OP ITEM QTY [PRICE]".
func ParseLine(text string) (Movement, error) {
	fields := strings.Fields(text)
	if len(fields) < 3 || len(fields) > 4 {
		return Movement{}, fmt.Errorf("want 3 or 4 fields, got %d", len(fields))
	}
	m := Movement{Item: fields[1]}
	switch strings.ToUpper(fields[0]) {
	case "IN":
		m.Op = In
	case "OUT":
		m.Op = Out
	case "ADJ":
		m.Op = Adjust
	default:
		return Movement{}, fmt.Errorf("%w %q", ErrUnknownOp, fields[0])
	}
	var err error
	if m.Qty, err = strconv.Atoi(fields[2]); err != nil {
		return Movement{}, fmt.Errorf("quantity: %w", err)
	}
	if m.Qty < 0 || (m.Qty == 0 && m.Op != Adjust) {
		return Movement{}, fmt.Errorf("quantity must be positive: %d", m.Qty)
	}
	if len(fields) == 4 && m.Op != In {
		return Movement{}, fmt.Errorf("%v takes no price", m.Op)
	} else if len(fields) == 4 {
		if m.Price, err = strconv.ParseFloat(fields[3], 64); err != nil {
			return Movement{}, fmt.Errorf("price: %w", err)
		}
	}
	return m, nil
}

// Item is the stock of one item; Cost is what its units in stock cost.
type Item struct {
	Name string
	Qty  int
	Cost float64
}

func (it Item) UnitCost() float64 {
	if it.Qty == 0 {
		return 0
	}
	return it.Cost / float64(it.Qty)
}

// Ledger applies movements in order.
type Ledger struct {
	items map[string]Item
}

func NewLedger() *Ledger {
	return &Ledger{items: make(map[string]Item)}
}

// Apply records one movement; a failed OUT changes nothing.
func (l *Ledger) Apply(m Movement) error {
	it := l.items[m.Item]
	it.Name = m.Item
	switch m.Op {
	case In:
		it.Qty += m.Qty
		it.Cost += float64(m.Qty) * m.Price
	case Out:
		if m.Qty > it.Qty {
			return fmt.Errorf("%w: %s has %d, wants %d", ErrInsufficient, m.Item, it.Qty, m.Qty)
		}
		it.Cost -= float64(m.Qty) * it.UnitCost()
		it.Qty -= m.Qty
	case Adjust:
		it.Cost = float64(m.Qty) * it.UnitCost()
		it.Qty = m.Qty
	}
	if it.Qty == 0 {
		it.Cost = 0
	}
	l.items[m.Item] = it
	return nil
}

// Items sorts by "qty" or "value" (most first), then by name.
func (l *Ledger) Items(by string) []Item {
	items := make([]Item, 0, len(l.items))
	for _, it := range l.items {
		items = append(items, it)
	}
	sort.Slice(items, func(i, j int) bool {
		a, b := items[i], items[j]
		if by == "qty" && a.Qty != b.Qty {
			return a.Qty > b.Qty
		}
		if by == "value" && a.Cost != b.Cost {
			return a.Cost > b.Cost
		}
		return a.Name < b.Name
	})
	return items
}
