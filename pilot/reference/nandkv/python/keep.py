# The needed-record test: which records must survive the erase of a page.


def needed(chip, store, n, victim):
    """Must record n (on page `victim`) be copied away before that page is erased?"""
    outside = [a for a in range(chip.size()) if chip.page_of(a) != victim]
    if any(chip.slot[a] == n for a in outside):
        return False  # a copy already lives elsewhere
    rec = store.records[n]
    k = rec.key
    if rec.is_value:
        # The current version, or a version some live snapshot shows.
        return store.version(k) == n or store.pinned_by_snapshot(k, n)
    # A delete record matters only while the key is gone, it is the key's newest record, and
    # older records of the key would otherwise become the newest.
    if k in store.current:
        return False
    newest = max((x for _, x in chip.records() if store.key_of(x) == k), default=None)
    if newest != n:
        return False
    return any(chip.slot[a] is not None and store.key_of(chip.slot[a]) == k and chip.slot[a] < n
               for a in outside)
