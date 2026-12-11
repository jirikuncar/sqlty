package engine

import "encoding/json"

// Comment is a comment of a Go file that starts with sqlty:, on its 1-based Line, Text
// with its //.
type Comment struct {
	Line int
	Text string
}

// MarshalJSON writes the comment as the engine reads it, [line, text].
func (c Comment) MarshalJSON() ([]byte, error) {
	return json.Marshal([]any{c.Line, c.Text})
}

// Found is a finding of the analyzer: its Rule on its 1-based Line.
type Found struct {
	Line int
	Rule string
}

// MarshalJSON writes the finding as the engine reads it, [line, rule].
func (f Found) MarshalJSON() ([]byte, error) {
	return json.Marshal([]any{f.Line, f.Rule})
}

// Unused is an unused-ignore finding about Comment, an index of the comments sent.
type Unused struct {
	Comment int    `json:"comment"`
	Message string `json:"message"`
}

// Suppressed is what comments leave of the findings sent: the indexes of those Kept, in
// order, and an Unused finding for each comment, or rule of one, that suppresses nothing.
type Suppressed struct {
	Kept   []int    `json:"kept"`
	Unused []Unused `json:"unused"`
	failure
}

type suppressRequest struct {
	Comments []Comment `json:"comments"`
	Found    []Found   `json:"found"`
}
