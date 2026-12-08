# Shared constants and the one failure this design can meet.

# The answer for "no slot": a DEL that writes no record, a GET or READ of a missing key.
NONE = 4294967295


class Stuck(Exception):
    """This design found no valid next step (no page to write, or no way to keep the wear gap)."""
