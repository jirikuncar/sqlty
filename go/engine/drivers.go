package engine

// Drivers is what the engine's driver definitions say about Go drivers.
type Drivers struct {
	Drivers []Driver `json:"drivers"`
	failure
}

// Driver is one driver's definition: the calls that run a query and the qualified type
// patterns (pkg.Name, pkg.Prefix*, pkg.*) of its query options, placeholder rewriters,
// parameter namers, mapping changers, nullable types and NULL wrappers.
type Driver struct {
	Name         string       `json:"name"`
	Calls        []DriverCall `json:"calls"`
	Options      []string     `json:"options"`
	Rewriters    []string     `json:"rewriters"`
	Namers       []string     `json:"namers"`
	Mappers      []string     `json:"mappers"`
	Nullable     []string     `json:"nullable"`
	NullWrappers []string     `json:"null_wrappers"`
}

// DriverCall is a call that runs a query: methods of any type in Packages, or of Type only,
// and qualified package Functions; Dest is "one" or "slice" when it scans into the
// argument before the query, DestNames how it names the columns of a struct's fields.
type DriverCall struct {
	ID         string   `json:"id"`
	Packages   []string `json:"packages"`
	Methods    []string `json:"methods"`
	Functions  []string `json:"functions"`
	Type       string   `json:"type"`
	Dest       string   `json:"dest"`
	DestNames  string   `json:"dest_names"`
	Behaviours []string `json:"behaviours"`
}
