package overlay

import (
	"slices"
	"strings"
	"unicode"
	"unicode/utf8"

	"github.com/tzbk/t4-go/internal/media"
)

// How far a drawing or an automatic screenshot may be from the words it illustrates.
const (
	drawingReachMs = 2500
	photoReachMs   = 3000
)

// note is one phrase. source identifies the window captured while it was said, 0 when
// nothing was being captured.
type note struct {
	from, to int64
	source   int
	text     string
	cues     []cue
}

// cue is a pointing word: the byte offset where it ends and when it was said.
type cue struct {
	end int
	ms  int64
}

func (n note) middle() int64 { return n.from + (n.to-n.from)/2 }

// newNote places the pointing words in time. Without measured times it assumes the
// words are spread evenly over the phrase.
func newNote(text string, from, to int64, source int, measured []int64) note {
	to = max(from, to)
	n := note{from: from, to: to, source: source, text: text}
	if source == 0 {
		return n
	}
	words := media.SplitWords(text)
	found := 0
	for i, w := range words {
		if w.Cue == "" {
			continue
		}
		ms := from + (to-from)*int64(2*i+1)/int64(2*len(words))
		if found < len(measured) {
			ms = min(to, from+measured[found])
		}
		found++
		if k := len(n.cues); k > 0 && n.cues[k-1].ms == ms {
			continue
		}
		n.cues = append(n.cues, cue{end: w.End, ms: ms})
	}
	return n
}

// mark is a saved image. Drawings and manual screenshots win over automatic ones.
type mark struct {
	ms     int64
	path   string
	manual bool
	source int
}

// notebook keeps notes and marks in the order they happened, whatever order the
// transcripts and the images arrive in.
type notebook struct {
	notes []note
	marks []mark
}

func (b *notebook) addNote(n note) {
	if n.text == "" {
		return
	}
	i := len(b.notes)
	for i > 0 && b.notes[i-1].middle() > n.middle() {
		i--
	}
	b.notes = slices.Insert(b.notes, i, n)
}

func distance(a, b int64) int64 { return max(a-b, b-a) }

func (b *notebook) markFor(ms int64, source int) (int, bool) {
	for _, manual := range []bool{true, false} {
		best, reach := -1, int64(photoReachMs)
		if manual {
			reach = drawingReachMs
		}
		for i, m := range b.marks {
			if d := distance(ms, m.ms); m.source == source && m.manual == manual && d <= reach {
				best, reach = i, d
			}
		}
		if best >= 0 {
			return best, true
		}
	}
	return 0, false
}

// needsPhoto is false when a drawing already illustrates that moment.
func (b *notebook) needsPhoto(ms int64, source int) bool {
	i, ok := b.markFor(ms, source)
	return !ok || (!b.marks[i].manual && b.marks[i].ms != ms)
}

func (b *notebook) addMark(m mark) {
	if slices.ContainsFunc(b.marks, func(o mark) bool { return o.path == m.path }) {
		return
	}
	if m.manual {
		b.marks = slices.DeleteFunc(b.marks, func(o mark) bool {
			return !o.manual && o.source == m.source && distance(o.ms, m.ms) <= drawingReachMs
		})
	} else if !b.needsPhoto(m.ms, m.source) {
		return
	}
	i := len(b.marks)
	for i > 0 && b.marks[i-1].ms > m.ms {
		i--
	}
	b.marks = slices.Insert(b.marks, i, m)
}

// place is where a mark goes: inside note at a byte offset, or right before its first
// word when at is 0.
type place struct{ note, at int }

func (b *notebook) places() []place {
	out := make([]place, len(b.marks))
	near := make([]int64, len(b.marks))
	for i := range out {
		out[i], near[i] = place{note: len(b.notes)}, photoReachMs+1
	}
	for j, n := range b.notes {
		for _, c := range n.cues {
			i, ok := b.markFor(c.ms, n.source)
			if !ok {
				continue
			}
			if d := distance(b.marks[i].ms, c.ms); d < near[i] {
				out[i], near[i] = place{j, c.end}, d
			}
		}
	}
	for i, m := range b.marks {
		if near[i] <= photoReachMs {
			continue
		}
		for j, n := range b.notes {
			if n.source != 0 && n.source == m.source && m.ms >= n.from && m.ms <= n.to {
				out[i] = place{j, n.offsetAt(m.ms)}
				break
			}
			if m.ms < n.middle() && out[i].note == len(b.notes) {
				out[i].note = j
			}
		}
	}
	return out
}

// offsetAt is the end of the word being said at ms.
func (n note) offsetAt(ms int64) int {
	words := media.SplitWords(n.text)
	if n.to <= n.from || len(words) == 0 {
		return len(n.text)
	}
	return words[max(1, int64(len(words))*(ms-n.from)/(n.to-n.from))-1].End
}

// segments writes the notes as one flowing text with every mark where it belongs.
// names has the file name of each mark.
func (b *notebook) segments(names []string) flow {
	places := b.places()
	var out flow
	for j := range len(b.notes) + 1 {
		type insert struct {
			at   int
			name string
		}
		var inside []insert
		for i, p := range places {
			if p.note == j {
				inside = append(inside, insert{p.at, names[i]})
			}
		}
		slices.SortStableFunc(inside, func(a, b insert) int { return a.at - b.at })
		var text string
		if j < len(b.notes) {
			text = b.notes[j].text
		}
		out.space()
		last := 0
		for _, in := range inside {
			out.write(text[last:in.at])
			out.file(in.name)
			last = in.at
		}
		out.write(text[last:])
	}
	return out
}

// flow is a text with files inside it.
type flow []AnnotateSegment

// space separates what comes next from what is already written.
func (f *flow) space() {
	if n := len(*f); n > 0 && !strings.HasSuffix((*f)[n-1].Text, " ") {
		f.write(" ")
	}
}

func (f *flow) write(text string) {
	n := len(*f)
	switch {
	case text == "":
	case n > 0 && (*f)[n-1].File == "":
		(*f)[n-1].Text += text
	default:
		if n > 0 {
			// Only closing punctuation may touch the file before it.
			if r, _ := utf8.DecodeRuneInString(text); !unicode.IsSpace(r) && !strings.ContainsRune(".,;:!?…)]}»", r) {
				text = " " + text
			}
		}
		*f = append(*f, AnnotateSegment{Text: text})
	}
}

func (f *flow) file(name string) {
	f.space()
	*f = append(*f, AnnotateSegment{File: name})
}

// trimmed drops the space left before a note that never came.
func (f flow) trimmed() []AnnotateSegment {
	if n := len(f); n > 0 && f[n-1].File == "" {
		if f[n-1].Text = strings.TrimRight(f[n-1].Text, " "); f[n-1].Text == "" {
			f = f[:n-1]
		}
	}
	return f
}
