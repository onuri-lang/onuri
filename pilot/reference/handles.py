class File:
    def __init__(self, id):
        self.h = host.file_open(id)

    def close(self):
        host.file_close(self.h)


def archive(f):
    f.close()


def main():
    total = 0
    for i in range(host.input_len()):
        f = File(host.input(i))
        total += host.file_read(f.h)
        archive(f)
        host.output(total)


main()
