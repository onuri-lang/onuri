class File:
    def __init__(self, id):
        self.h = host.file_open(id)

    def close(self):
        host.file_close(self.h)


def main():
    n = host.input_len() - 1
    limit = host.input(n)
    total = added = 0
    for i in range(n):
        f = File(host.input(i))
        v = host.file_read(f.h)
        f.close()
        if total + v > limit:
            break
        total += v
        added += 1
        host.output(total)
    host.output(added)


main()
