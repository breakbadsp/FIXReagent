"""Regenerate the built-in dictionaries from the pinned FIX Unified Repository."""
import hashlib
import json
import subprocess
import sys
import xml.etree.ElementTree as ET
from io import BytesIO
from pathlib import Path
from zipfile import ZipFile

SOURCE = "https://fixtrading.org/packages/fix-4-0-fix-5-0-sp2-unified-repository/?wpdmdl=2323"
SHA256 = "54c498a82cb40962fdbd25cd74f0594af0a296aa80daa45f0285c2cacbde55f7"
ENTRY = "fix_repository_2010_edition_20200402/Unified/FixRepository.xml"
OUTPUT = Path(__file__).resolve().parents[1] / "data"


def members(node, names, fields):
    for child in node:
        key = child.attrib["id"]
        required = child.get("required") == "1"
        if child.tag == "componentRef":
            name = names[key]
            if name not in ("StandardHeader", "StandardTrailer"):
                yield {"Component": [name, required]}
        elif child.tag == "repeatingGroup":
            assert key in fields
            yield {"Group": [int(key), required, list(members(child, names, fields))]}
        else:
            assert child.tag == "fieldRef" and key in fields
            yield {"Field": [int(key), required]}


def dictionary(version, pairs):
    fields = {}
    for field in version.find("fields"):
        values = {v.attrib["value"]: v.attrib["symbolicName"] for v in field}
        assert len(values) == len(field)
        fields[field.attrib["id"]] = dict(name=field.attrib["name"],
            kind=field.attrib["type"].upper(), values=values)

    # 4.3 omits associatedDataTag. Only reuse a verified pair with both tags present.
    lengths = {length: data for length, data in pairs.items()
               if length in fields and data in fields and fields[data]["kind"] == "DATA"}
    assert set(lengths.values()) == {k for k, v in fields.items() if v["kind"] == "DATA"}
    names = {c.attrib["id"]: c.attrib["name"] for c in version.find("components")}
    components = {c.attrib["name"]: list(members(c, names, fields))
                  for c in version.find("components")}
    messages = {m.attrib["msgType"]: dict(name=m.attrib["name"],
                members=list(members(m, names, fields))) for m in version.find("messages")}
    assert len(messages) == len(version.find("messages"))
    header = components.pop("StandardHeader")
    trailer = components.pop("StandardTrailer")
    return dict(fields=fields, messages=messages, lengths={k: int(v) for k, v in lengths.items()},
                components=components, header=header, trailer=trailer)


def main():
    if len(sys.argv) > 1:
        archive = Path(sys.argv[1]).read_bytes()
    else:
        archive = subprocess.check_output(["curl", "-fsSL", "--max-time", "60", SOURCE])
    if hashlib.sha256(archive).hexdigest() != SHA256:
        sys.exit("Unexpected FIX Repository checksum")
    with ZipFile(BytesIO(archive)) as source:
        root = ET.fromstring(source.read(ENTRY))
    versions = [root.find(f"fix[@version='FIX.4.{minor}']") for minor in (2, 3, 4)]
    pairs = {}
    for version in versions:
        for field in version.findall("fields/field[@associatedDataTag]"):
            key, value = field.attrib["id"], field.attrib["associatedDataTag"]
            if pairs.setdefault(key, value) != value:
                sys.exit(f"Conflicting data pair for {key}")
    previous = None
    for version in versions:
        name = version.get("version")
        result = dictionary(version, pairs)
        print(name, len(result["fields"]), "fields,", len(result["messages"]), "messages")
        if previous:
            old = previous["fields"]
            new = result["fields"]
            changed = [tag for tag in old.keys() & new.keys() if old[tag] != new[tag]]
            print("Field definitions since previous version:",
                  len(new.keys() - old.keys()), "added,",
                  len(old.keys() - new.keys()), "removed,",
                  len(changed), "changed")
        previous = result
        (OUTPUT / f"{name}.json").write_text(json.dumps(result, indent=1) + "\n")


if __name__ == "__main__":
    main()
