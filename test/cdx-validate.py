#!/usr/bin/env python3
"""Usage: test/cdx-validate.py <schema-dir> <bom.json>

Validates <bom.json> against the official CycloneDX 1.5 JSON schema (T09.3).
<schema-dir> holds bom-1.5.schema.json and spdx.schema.json as published by the CycloneDX
specification repository: test/schema/cyclonedx-1.5, whose README.md names the source.
The third file the schema refers to, jsf-0.82.schema.json, describes the "signature"
property only and is not kept there; a document that carries a signature is not validated
but refused with exit 2 (the schema file cannot be read), never passed.

A small JSON Schema draft-07 validator, standard library only, so the test installs
nothing. It implements every keyword those schema files use (and the ones of the signature
schema) and refuses to run (exit 2) on a keyword it does not know, so nothing in the
schema is skipped silently.
One exception, named here: "format" is asserted for date-time only; iri-reference, uri and
idn-email are annotations (draft-07 leaves asserting a format to the validator).

date-time is RFC 3339 section 5.6, checked for real dates and times, not only for shape:
the day must exist in that month of that year (proleptic Gregorian leap years), hours 00-23,
minutes 00-59, seconds 00-59, an optional fraction of one or more digits, then "Z" or a
numeric offset +hh:mm / -hh:mm with hh 00-23 and mm 00-59 ("-00:00" included). "T" and "Z"
may be lower case, as the RFC allows. A leap second, seconds = 60, is accepted only where
section 5.7 puts one: at 23:59:60 UTC (after applying the offset) on the last day of a
month. Which months really had one would need a table, which this does not carry.

Exit status: 0 valid, 1 invalid (one line per violation), 2 usage or schema problem.
"""

import json
import os
import re
import sys

ENTRY = "bom-1.5.schema.json"
ANNOTATIONS = {"$schema", "$id", "$comment", "title", "description", "examples", "default"}
# Keywords whose value is one schema, a list of schemas, or a map of name -> schema.
SCHEMA_KEYWORDS = {"additionalProperties", "additionalItems", "if", "then", "else", "not"}
SCHEMA_LIST_KEYWORDS = {"allOf", "anyOf", "oneOf"}
SCHEMA_MAP_KEYWORDS = {"properties", "definitions"}
ASSERTIONS = {
    "type", "enum", "const", "required", "pattern", "minLength", "maxLength", "minimum",
    "maximum", "minItems", "maxItems", "uniqueItems", "items", "format", "$ref",
}
KNOWN = ANNOTATIONS | SCHEMA_KEYWORDS | SCHEMA_LIST_KEYWORDS | SCHEMA_MAP_KEYWORDS | ASSERTIONS
FORMATS_NOT_ASSERTED = {"iri-reference", "idn-email", "uri"}
DATE_TIME = re.compile(
    r"([0-9]{4})-([0-9]{2})-([0-9]{2})[Tt]([0-9]{2}):([0-9]{2}):([0-9]{2})(?:\.[0-9]+)?"
    r"(?:[Zz]|([+-])([0-9]{2}):([0-9]{2}))"
)


class SchemaError(Exception):
    pass


def days_in_month(year, month):
    if month == 2:
        return 29 if year % 4 == 0 and (year % 100 != 0 or year % 400 == 0) else 28
    return 30 if month in (4, 6, 9, 11) else 31


def is_date_time(text):
    """RFC 3339 date-time with a real calendar date and clock time (see the top of this file)."""
    m = DATE_TIME.fullmatch(text)
    if not m:
        return False
    year, month, day, hour, minute, second = (int(g) for g in m.groups()[:6])
    sign, off_hour, off_minute = m.group(7), int(m.group(8) or 0), int(m.group(9) or 0)
    if not 1 <= month <= 12 or not 1 <= day <= days_in_month(year, month):
        return False
    if hour > 23 or minute > 59 or second > 60 or off_hour > 23 or off_minute > 59:
        return False
    if second == 60:
        # A leap second: 23:59:60 UTC on the last day of a month. In UTC that minute is
        # either 23:59 of the local date or, with a positive offset, of the day before.
        offset = (off_hour * 60 + off_minute) * (-1 if sign == "-" else 1)
        utc_minute = hour * 60 + minute - offset
        if utc_minute == 23 * 60 + 59:
            return day == days_in_month(year, month)
        return utc_minute == -1 and day == 1
    return True


def json_type(value):
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "boolean"
    if isinstance(value, int):
        return "integer"
    if isinstance(value, float):
        return "integer" if value.is_integer() else "number"
    if isinstance(value, str):
        return "string"
    if isinstance(value, list):
        return "array"
    return "object"


def same(a, b):
    """JSON equality: 1 and true are different values, 1 and 1.0 are the same."""
    kind = json_type(a)
    if kind != json_type(b):
        return False
    if kind in ("integer", "number"):
        return a == b
    return canonical(a) == canonical(b)


def canonical(value):
    return json.dumps(value, sort_keys=True)


class Validator:
    def __init__(self, schema_dir):
        self.schema_dir = schema_dir
        self.docs = {}

    def load(self, name):
        if name not in self.docs:
            if os.path.basename(name) != name:
                raise SchemaError(f"schema reference outside the schema directory: {name}")
            path = os.path.join(self.schema_dir, name)
            try:
                with open(path, encoding="utf-8") as f:
                    doc = json.load(f)
            except (OSError, ValueError) as e:
                raise SchemaError(f"cannot read schema {path}: {e}") from e
            self.docs[name] = doc
            self.audit(doc, name, "#")
        return self.docs[name]

    def audit(self, schema, name, where):
        """Every keyword of every subschema must be one this validator implements."""
        if isinstance(schema, bool):
            return
        if not isinstance(schema, dict):
            raise SchemaError(f"{name}{where}: a schema must be an object or a boolean")
        for key, value in schema.items():
            if key not in KNOWN:
                raise SchemaError(f"{name}{where}: keyword not implemented: {key}")
            if key in SCHEMA_KEYWORDS:
                self.audit(value, name, f"{where}/{key}")
            elif key in SCHEMA_LIST_KEYWORDS:
                for i, sub in enumerate(value):
                    self.audit(sub, name, f"{where}/{key}/{i}")
            elif key in SCHEMA_MAP_KEYWORDS:
                for prop, sub in value.items():
                    self.audit(sub, name, f"{where}/{key}/{prop}")
            elif key == "items":
                for i, sub in enumerate(value if isinstance(value, list) else [value]):
                    self.audit(sub, name, f"{where}/items/{i}")
            elif key == "format" and value != "date-time" and value not in FORMATS_NOT_ASSERTED:
                raise SchemaError(f"{name}{where}: format not known: {value}")

    def resolve(self, ref, base):
        name, _, pointer = ref.partition("#")
        name = name or base
        node = self.load(name)
        for part in [p for p in pointer.split("/") if p]:
            part = part.replace("~1", "/").replace("~0", "~")
            if not isinstance(node, dict) or part not in node:
                raise SchemaError(f"unresolvable $ref {ref} (from {base})")
            node = node[part]
        return node, name

    def valid(self, value, schema, base):
        return not self.check(value, schema, base, "")

    def check(self, value, schema, base, path):
        """Returns the list of violations of <schema> by <value> (empty: valid)."""
        if schema is True:
            return []
        if schema is False:
            return [f"{path or '/'}: not allowed here"]
        errors = []
        here = path or "/"
        kind = json_type(value)

        if "$ref" in schema:
            target, target_base = self.resolve(schema["$ref"], base)
            errors += self.check(value, target, target_base, path)
        if "type" in schema:
            wanted = schema["type"] if isinstance(schema["type"], list) else [schema["type"]]
            if kind not in wanted and not (kind == "integer" and "number" in wanted):
                errors.append(f"{here}: is {kind}, must be {' or '.join(wanted)}")
        if "enum" in schema and not any(same(value, e) for e in schema["enum"]):
            errors.append(f"{here}: {canonical(value)[:60]} is not one of the allowed values")
        if "const" in schema and not same(value, schema["const"]):
            errors.append(f"{here}: must be {canonical(schema['const'])}")

        if kind == "string":
            if "pattern" in schema and not re.search(schema["pattern"], value):
                errors.append(f"{here}: does not match {schema['pattern']}")
            if "minLength" in schema and len(value) < schema["minLength"]:
                errors.append(f"{here}: shorter than {schema['minLength']}")
            if "maxLength" in schema and len(value) > schema["maxLength"]:
                errors.append(f"{here}: longer than {schema['maxLength']}")
            if schema.get("format") == "date-time" and not is_date_time(value):
                errors.append(f"{here}: not a date-time")
        if kind in ("integer", "number"):
            if "minimum" in schema and value < schema["minimum"]:
                errors.append(f"{here}: below the minimum {schema['minimum']}")
            if "maximum" in schema and value > schema["maximum"]:
                errors.append(f"{here}: above the maximum {schema['maximum']}")

        if kind == "object":
            props = schema.get("properties", {})
            for name in schema.get("required", []):
                if name not in value:
                    errors.append(f"{here}: required property missing: {name}")
            for name, item in value.items():
                if name in props:
                    errors += self.check(item, props[name], base, f"{path}/{name}")
                elif "additionalProperties" in schema:
                    extra = schema["additionalProperties"]
                    if extra is False:
                        errors.append(f"{here}: property not allowed: {name}")
                    else:
                        errors += self.check(item, extra, base, f"{path}/{name}")

        if kind == "array":
            if "minItems" in schema and len(value) < schema["minItems"]:
                errors.append(f"{here}: fewer than {schema['minItems']} items")
            if "maxItems" in schema and len(value) > schema["maxItems"]:
                errors.append(f"{here}: more than {schema['maxItems']} items")
            if schema.get("uniqueItems"):
                seen = set()
                for i, item in enumerate(value):
                    key = canonical(item)
                    if key in seen:
                        errors.append(f"{path}/{i}: duplicate item")
                    seen.add(key)
            items = schema.get("items")
            if isinstance(items, list):
                for i, item in enumerate(value):
                    if i < len(items):
                        errors += self.check(item, items[i], base, f"{path}/{i}")
                    elif "additionalItems" in schema:
                        errors += self.check(item, schema["additionalItems"], base, f"{path}/{i}")
            elif items is not None:
                for i, item in enumerate(value):
                    errors += self.check(item, items, base, f"{path}/{i}")

        for sub in schema.get("allOf", []):
            errors += self.check(value, sub, base, path)
        if "anyOf" in schema and not any(self.valid(value, s, base) for s in schema["anyOf"]):
            errors.append(f"{here}: matches none of the anyOf alternatives")
        if "oneOf" in schema:
            hits = sum(1 for s in schema["oneOf"] if self.valid(value, s, base))
            if hits != 1:
                errors.append(f"{here}: matches {hits} of the oneOf alternatives, must match exactly one")
        if "not" in schema and self.valid(value, schema["not"], base):
            errors.append(f"{here}: matches a schema it must not match")
        if "if" in schema:
            branch = "then" if self.valid(value, schema["if"], base) else "else"
            if branch in schema:
                errors += self.check(value, schema[branch], base, path)
        return errors


def main():
    if len(sys.argv) != 3:
        print(__doc__.strip().splitlines()[0], file=sys.stderr)
        return 2
    schema_dir, bom_path = sys.argv[1], sys.argv[2]
    try:
        with open(bom_path, encoding="utf-8") as f:
            bom = json.load(f)
    except (OSError, ValueError) as e:
        print(f"cdx-validate: {bom_path}: {e}")
        return 1
    validator = Validator(schema_dir)
    try:
        # Both files are read and audited up front, used by this document or not.
        for name in (ENTRY, "spdx.schema.json"):
            validator.load(name)
        errors = validator.check(bom, validator.load(ENTRY), ENTRY, "")
    except SchemaError as e:
        print(f"cdx-validate: {e}", file=sys.stderr)
        return 2
    for line in errors:
        print(f"cdx-validate: {line}")
    if not errors:
        print(f"cdx-validate: {bom_path}: valid against {ENTRY}")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
