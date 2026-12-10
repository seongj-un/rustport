// Package report formats the stock table.
package report

import (
	"fmt"
	"strings"

	"invstock/internal/stock"
)

// Totals sums up the table.
type Totals struct {
	Items, Units, Low int
	Cost              float64
}

// Formatter writes the parts of the table.
type Formatter interface {
	Header() string
	Row(it stock.Item, low bool) string
	Footer(t Totals) string
}

type Text struct{ Width int }

func (t Text) Header() string {
	return fmt.Sprintf("%-*s %6s %10s %9s\n%s\n", t.Width, "ITEM", "QTY", "UNIT", "VALUE", strings.Repeat("-", t.Width+29))
}

// Row is one item; a name wider than the column is cut with a "~".
func (t Text) Row(it stock.Item, low bool) string {
	name, mark := it.Name, ""
	if len(name) > t.Width {
		name = name[:t.Width-1] + "~"
	}
	if low {
		mark = " LOW"
	}
	return fmt.Sprintf("%-*s %6d %10.3f %9.2f%s\n", t.Width, name, it.Qty, it.UnitCost(), it.Cost, mark)
}

func (t Text) Footer(tot Totals) string {
	share := 0.0
	if tot.Items > 0 {
		share = 100 * float64(tot.Low) / float64(tot.Items)
	}
	return fmt.Sprintf("%s\n%-*s %6d %10s %9.2f\nlow stock: %d (%.1f%%)\n", strings.Repeat("-", t.Width+29),
		t.Width, fmt.Sprintf("%d items", tot.Items), tot.Units, "", tot.Cost, tot.Low, share)
}

type CSV struct{}

func (CSV) Header() string { return "item,qty,unit_cost,value,low\n" }

func (CSV) Row(it stock.Item, low bool) string {
	name := it.Name
	if strings.ContainsAny(name, ",\"") {
		name = `"` + strings.ReplaceAll(name, `"`, `""`) + `"`
	}
	return fmt.Sprintf("%s,%d,%.4f,%.2f,%t\n", name, it.Qty, it.UnitCost(), it.Cost, low)
}

func (CSV) Footer(t Totals) string {
	return fmt.Sprintf("TOTAL,%d,,%.2f,%d\n", t.Units, t.Cost, t.Low)
}

// New picks a formatter by name.
func New(name string) (Formatter, error) {
	switch name {
	case "text":
		return Text{Width: 12}, nil
	case "csv":
		return CSV{}, nil
	}
	return nil, fmt.Errorf("unknown format %q (want text or csv)", name)
}

// Render writes the table; an item is low below low units.
func Render(f Formatter, items []stock.Item, low int) (string, Totals) {
	var b strings.Builder
	var t Totals
	b.WriteString(f.Header())
	for _, it := range items {
		isLow := it.Qty < low
		if isLow {
			t.Low++
		}
		t.Items++
		t.Units += it.Qty
		t.Cost += it.Cost
		b.WriteString(f.Row(it, isLow))
	}
	b.WriteString(f.Footer(t))
	return b.String(), t
}
