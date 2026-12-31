package media

import (
	"strings"
	"unicode"
)

// Word is one spoken word. End is its byte offset in the text, before punctuation.
// Cue holds the normalized pointing word ("aca", "this"), or "".
type Word struct {
	End int
	Cue string
}

var pointingWords = map[string]bool{
	"aca": true, "aqui": true, "ahi": true, "alli": true, "alla": true,
	"esto": true, "este": true, "esta": true, "estos": true, "estas": true,
	"here": true, "this": true, "these": true,
}

var unaccent = strings.NewReplacer("á", "a", "é", "e", "í", "i", "ó", "o", "ú", "u")

func cueOf(word string) string {
	word = strings.ToLower(word)
	// "está" is a verb. Tell it apart from "esta" before removing accents.
	if word == "está" || word == "estás" {
		return ""
	}
	if word = unaccent.Replace(word); pointingWords[word] {
		return word
	}
	return ""
}

// SplitWords returns the words of a transcript in order.
func SplitWords(text string) []Word {
	var words []Word
	start := -1
	for i, r := range text {
		if unicode.IsLetter(r) || unicode.IsDigit(r) || unicode.IsMark(r) {
			if start < 0 {
				start = i
			}
		} else if start >= 0 {
			words = append(words, Word{End: i, Cue: cueOf(text[start:i])})
			start = -1
		}
	}
	if start >= 0 {
		words = append(words, Word{End: len(text), Cue: cueOf(text[start:])})
	}
	return words
}
