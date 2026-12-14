// Copyright 2026 The dyigo Authors. All rights reserved.
// Use of this source code is governed by a BSD-style
// license that can be found in the LICENSE file.

package testdeps

import (
	"errors"
	"fmt"
	"math"
	"os"
	"path/filepath"
	"reflect"
	"strconv"
	"strings"
)

// Corpus files as in internal/fuzz, which needs go/parser to read them: after a
// line with the version, a line for each argument such as int(-1) or []byte("x").

func (TestDeps) ReadCorpus(dir string, types []reflect.Type) ([]corpusEntry, error) {
	files, err := os.ReadDir(dir)
	if os.IsNotExist(err) {
		return nil, nil // No corpus to read
	} else if err != nil {
		return nil, fmt.Errorf("reading seed corpus from testdata: %v", err)
	}
	var corpus []corpusEntry
	var errs []error
	for _, file := range files {
		if file.IsDir() {
			continue
		}
		filename := filepath.Join(dir, file.Name())
		data, err := os.ReadFile(filename)
		if err != nil {
			return nil, fmt.Errorf("failed to read corpus file: %v", err)
		}
		vals, err := parseCorpus(string(data), types)
		if err != nil {
			errs = append(errs, fmt.Errorf("%q: %v", filename, err))
			continue
		}
		corpus = append(corpus, corpusEntry{Path: filename, Values: vals})
	}
	return corpus, errors.Join(errs...)
}

func (TestDeps) CheckCorpus(vals []any, types []reflect.Type) error {
	if len(vals) != len(types) {
		return fmt.Errorf("wrong number of values in corpus entry: %d, want %d", len(vals), len(types))
	}
	valsT := make([]reflect.Type, len(vals))
	for i, v := range vals {
		valsT[i] = reflect.TypeOf(v)
	}
	for i := range types {
		if valsT[i] != types[i] {
			return fmt.Errorf("mismatched types in corpus entry: %v, want %v", valsT, types)
		}
	}
	return nil
}

func parseCorpus(data string, types []reflect.Type) ([]any, error) {
	version, rest, _ := strings.Cut(data, "\n")
	if version = strings.TrimSuffix(version, "\r"); version != "go test fuzz v1" {
		return nil, fmt.Errorf("unmarshal: unknown encoding version: %s", version)
	}
	var vals []any
	for line := range strings.SplitSeq(rest, "\n") {
		if line = strings.TrimSpace(line); line == "" {
			continue
		}
		v, err := parseValue(line)
		if err != nil {
			return nil, fmt.Errorf("unmarshal: malformed line %q: %v", line, err)
		}
		vals = append(vals, v)
	}
	return vals, TestDeps{}.CheckCorpus(vals, types)
}

var corpusTypes = map[string]reflect.Type{
	"[]byte": reflect.TypeFor[[]byte](), "string": reflect.TypeFor[string](), "bool": reflect.TypeFor[bool](),
	"byte": reflect.TypeFor[byte](), "rune": reflect.TypeFor[rune](),
	"int": reflect.TypeFor[int](), "int8": reflect.TypeFor[int8](), "int16": reflect.TypeFor[int16](),
	"int32": reflect.TypeFor[int32](), "int64": reflect.TypeFor[int64](),
	"uint": reflect.TypeFor[uint](), "uint8": reflect.TypeFor[uint8](), "uint16": reflect.TypeFor[uint16](),
	"uint32": reflect.TypeFor[uint32](), "uint64": reflect.TypeFor[uint64](),
	"float32": reflect.TypeFor[float32](), "float64": reflect.TypeFor[float64](),
}

func parseValue(line string) (any, error) {
	typ, lit, ok := strings.Cut(line, "(")
	lit, closed := strings.CutSuffix(lit, ")")
	if !ok || !closed {
		return nil, errors.New("expected call expression")
	}
	typ, lit = strings.TrimSpace(typ), strings.TrimSpace(lit)
	switch typ {
	case "math.Float32frombits":
		bits, err := strconv.ParseUint(lit, 0, 32)
		return math.Float32frombits(uint32(bits)), err
	case "math.Float64frombits":
		bits, err := strconv.ParseUint(lit, 0, 64)
		return math.Float64frombits(bits), err
	}
	t := corpusTypes[typ]
	if t == nil {
		return nil, errors.New("expected []byte or primitive type")
	}
	v := reflect.New(t).Elem()
	var err error
	switch k := t.Kind(); {
	case k == reflect.Slice || k == reflect.String:
		var s string
		s, err = strconv.Unquote(lit)
		v.Set(reflect.ValueOf(s).Convert(t))
	case k == reflect.Bool:
		if lit != "true" && lit != "false" {
			return nil, errors.New("true or false required for type bool")
		}
		v.SetBool(lit == "true")
	case (typ == "byte" || typ == "rune") && strings.HasPrefix(lit, "'"):
		c, _, tail, err := strconv.UnquoteChar(lit[1:], '\'')
		if err != nil || tail != "'" {
			return nil, errors.New("malformed character literal")
		}
		if typ == "byte" && c >= 256 {
			return nil, errors.New("can only encode single byte to a byte type")
		}
		v.Set(reflect.ValueOf(c).Convert(t))
	case v.CanInt():
		var i int64
		i, err = strconv.ParseInt(lit, 0, t.Bits())
		v.SetInt(i)
	case v.CanUint():
		var i uint64
		i, err = strconv.ParseUint(lit, 0, t.Bits())
		v.SetUint(i)
	default:
		var f float64
		f, err = strconv.ParseFloat(lit, t.Bits())
		v.SetFloat(f)
	}
	return v.Interface(), err
}
