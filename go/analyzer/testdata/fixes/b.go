package fixes

type Contact struct {
	Name  string
	Email *string
}

type Pairs struct {
	Name, Nick string
}

type Shared struct {
	Name string
}

type Read struct {
	Name string
}

func Greet(r Read) string { return "hello " + r.Name }

type Gen[T any] struct {
	Name T
}
