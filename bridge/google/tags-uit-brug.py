# Runs inside the gfmt container (cwd /app) after the Google sign-in: every tracker (no phones) with its EIK
# and pairing time, as JSON on stdout. The caller writes it to a 0600 file; nothing is shown on a terminal.
import json
import sys

from NovaApi.ListDevices.nbe_list_devices import request_device_list
from ProtoDecoders import DeviceUpdate_pb2
from ProtoDecoders.decoder import parse_device_list_protobuf
from SpotApi.identity_key import retrieve_identity_key

out = []
for d in parse_device_list_protobuf(request_device_list()).deviceMetadata:
    if d.identifierInformation.type == DeviceUpdate_pb2.IDENTIFIER_ANDROID or not d.information.HasField("deviceRegistration"):
        continue
    reg = d.information.deviceRegistration
    entry = {
        "name": d.userDefinedDeviceName,
        "canonic_ids": [c.id for c in d.identifierInformation.canonicIds.canonicId],
        "model": reg.model,
        "manufacturer": reg.manufacturer,
        "pair_date": reg.pairDate,
    }
    try:
        entry["eik"] = retrieve_identity_key(reg).hex()
    except Exception as e:  # e.g. a tag shared by someone else: no key for this account
        entry["error"] = str(e)[:200]
    out.append(entry)
json.dump(out, sys.stdout)
