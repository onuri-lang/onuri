"""Machine word encoders and the planning error type."""

KIND_COMPUTE = 1
KIND_COPY = 2
KIND_SWAP = 3
KIND_CALL = 4


class PlanFail(Exception):
    """Raised when the planner cannot produce code for some block."""


def compute_word(value, rd, z):
    # z = 16*ra + rb for an OP, 0 for a CONST
    return (KIND_COMPUTE << 24) | (value << 16) | (rd << 8) | z


def copy_word(rd, rs):
    return (KIND_COPY << 24) | (rd << 8) | rs


def swap_word(ra, rb):
    return (KIND_SWAP << 24) | (ra << 8) | rb


def call_word(value):
    return (KIND_CALL << 24) | (value << 16)
