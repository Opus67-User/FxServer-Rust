import http.client
import json
import sys
from urllib.parse import urlencode

CASES = ("Immediate", "Denied", "DefaultDenied", "Handover", "Deferred", "DeferredDenied", "Combined")


def admission_transcript(port):
    transcript = {}
    for index, name in enumerate(CASES, 1):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        try:
            form = urlencode(dict(
                method="initConnect", name=name, guid=881100 + index,
                protocol=12, gameName="gta5", gameBuild="3889",
            ))
            conn.request("POST", "/client", form, {"Content-Type": "application/x-www-form-urlencoded"})
            response = conn.getresponse()
            records = []
            for line in response.read().splitlines():
                record = json.loads(line)
                token = record.pop("token", None)
                if token is not None:
                    record["hasToken"] = bool(token)
                records.append(record)
            transcript[name] = {"status": response.status, "records": records}
        finally:
            conn.close()
    return transcript


if __name__ == "__main__":
    print(json.dumps(admission_transcript(int(sys.argv[1])), indent=2, sort_keys=True))
