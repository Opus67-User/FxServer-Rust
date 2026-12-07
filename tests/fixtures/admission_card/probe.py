import http.client
import json
import sys
from urllib.parse import urlencode


def post(connection, fields):
    connection.request(
        "POST", "/client", urlencode(fields),
        {"Content-Type": "application/x-www-form-urlencoded"},
    )
    response = connection.getresponse()
    assert response.status == 200
    return response


def submit(port, **fields):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        return json.loads(post(connection, dict(method="submitCard", **fields)).read())
    finally:
        connection.close()


def probe(port, name, guid, choice):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        response = post(connection, dict(
            method="initConnect", name=name, guid=guid,
            protocol=12, gameName="gta5", gameBuild="3889",
        ))
        for line in iter(response.readline, b""):
            frame = json.loads(line)
            if "card" in frame:
                break
        else:
            raise RuntimeError("Admission ended before sending the card")
        token = frame["token"]
        assert frame["defer"] and frame["deferVersion"] == 2 and token
        assert submit(port, token=token) == {"error": "fields missing"}
        assert submit(port, token="unknown", data="{}") == {"error": "no client"}
        assert submit(port, token=token, data="{broken") == {"result": "ok"}
        assert submit(port, token=token, data=json.dumps({"choice": choice}, separators=(",", ":"))) == {"result": "ok"}
        final = None
        for line in iter(response.readline, b""):
            record = json.loads(line)
            if not record.get("defer"):
                final = record
                break
        assert final is not None
        if choice == "yes":
            assert final["token"] == token
            assert submit(port, token=token, data="{}") == {"result": "ok"}
        else:
            assert final == {"error": "Card declined."}
        return dict(card=json.loads(frame["card"]), accepted="token" in final, error=final.get("error"))
    finally:
        connection.close()


if __name__ == "__main__":
    port = int(sys.argv[1])
    base_guid = int(sys.argv[2]) if len(sys.argv) > 2 else 755500
    print(json.dumps([
        probe(port, "Table", base_guid + 1, "yes"),
        probe(port, "Serialized", base_guid + 2, "no"),
    ], sort_keys=True))
