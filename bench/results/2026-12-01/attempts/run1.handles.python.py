import host


class File:
    def __init__(self, fid):
        self.h = host.file_open(fid)
        self.open = True

    def read(self):
        return host.file_read(self.h)

    def close(self):
        if self.open:
            self.open = False
            host.file_close(self.h)


def archive(f):
    f.close()


def main():
    total = 0
    for i in range(host.input_len()):
        f = File(host.input(i))
        total = (total + f.read()) & 0xFFFFFFFF
        archive(f)
        host.output(total)


main()
