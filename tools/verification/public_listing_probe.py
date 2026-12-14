import argparse
import struct
import sys
import urllib.request

DIRECTORY = "https://frontend.cfx-services.net/api/servers/streamRedir/"


def contains_marker(stream, marker):
    seen_record = False
    while prefix := stream.read(4):
        if len(prefix) != 4:
            raise ValueError("truncated server record length")
        length = struct.unpack("<I", prefix)[0]
        if length == 0 or length > 16 * 1024 * 1024:
            raise ValueError("unexpected server record length")
        record = stream.read(length)
        if len(record) != length:
            raise ValueError("truncated server record")
        seen_record = True
        if marker in record:
            return True
    if not seen_record:
        raise ValueError("empty server directory response")
    return False


def main():
    parser = argparse.ArgumentParser(description="Find a unique test hostname marker in the public Cfx server directory.")
    parser.add_argument("marker", help="fresh ASCII test marker included in sv_hostname for this run")
    args = parser.parse_args()
    if not args.marker.isascii() or not args.marker.strip():
        parser.error("use a non-empty ASCII test marker")
    try:
        with urllib.request.urlopen(DIRECTORY, timeout=30) as response:
            matched = contains_marker(response, args.marker.encode("ascii"))
    except (OSError, ValueError) as error:
        print(f"Directory check failed: {error}", file=sys.stderr)
        return 2
    print("Test marker found" if matched else "Test marker absent from this directory snapshot")
    return 0 if matched else 1


if __name__ == "__main__":
    sys.exit(main())
