package cpu

// doinit reports no optional instructions: the library would use them in
// assembly only, which dyigo does not compile.
func doinit() {}

// Name returns an empty string, meaning unknown.
func Name() string { return "" }
