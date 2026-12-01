class File:
    def __init__(self, id):
        self.h = host.file_open(id)
        self.open = True

    def read(self):
        return host.file_read(self.h)

    def close(self):
        if self.open:
            self.open = False
            host.file_close(self.h)


def main():
    n = host.input_len()
    limit = host.input(n - 1)
    total = 0
    count = 0
    for i in range(n - 1):
        f = File(host.input(i))
        v = f.read()
        f.close()
        if total + v > limit:
            break
        total += v
        count += 1
        host.output(total)
    host.output(count)


main()
