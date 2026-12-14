package runtime

import (
	"internal/abi"
	"internal/runtime/maps"
)

// rtMapIterInit prepares a range loop, which calls mapIterNext before each
// iteration.
func rtMapIterInit(t *abi.MapType, m *maps.Map, it *maps.Iter) { it.Init(t, m) }
