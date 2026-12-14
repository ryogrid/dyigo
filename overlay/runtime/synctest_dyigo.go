package runtime

import "unsafe"

// Associations of objects with bubbles are kept in the table of mfinal.go.

type specialBubble struct{}

const _KindSpecialBubble = 3

func getOrSetBubbleSpecial(p unsafe.Pointer, bubbleid uint64, add bool) (assoc int) {
	if base, _ := rt_object(p); base == 0 {
		return bubbleAssocUnbubbled
	}
	// Not an address, which the collector does not mind.
	id := unsafe.Pointer(uintptr(bubbleid))
	if add && rt_special_add(p, _KindSpecialBubble, id) {
		return bubbleAssocCurrentBubble
	}
	switch rt_special_get(p, _KindSpecialBubble) {
	case nil:
		return bubbleAssocUnbubbled
	case id:
		return bubbleAssocCurrentBubble
	}
	return bubbleAssocOtherBubble
}

//go:linkname synctest_disassociate internal/synctest.disassociate
func synctest_disassociate(p unsafe.Pointer) { rt_special_remove(p, _KindSpecialBubble, nil) }
