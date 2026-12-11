"""Check the compatibility report of the dashboard page.

    python3 -B tools/site/check_dashboard.py [--data FILE] [--schema FILE]

The report (site/data/latest.json) must match its JSON schema
(site/data/dashboard.schema.json), and each count of a summary group must
equal the number of rows of that group with the same status.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
GROUPS = ("inputFormats", "outputFormats", "extensions", "options")
SUMMARY_KEY_OF_STATUS = {"passing": "passing", "partial": "partial", "failing": "failing", "not_applicable": "notApplicable"}
KEYWORDS = {
    "$schema", "$id", "title", "description", "type", "const", "enum", "pattern", "minLength",
    "minimum", "required", "properties", "additionalProperties", "items",
}


def validate(instance: object, schema: dict, path: str = "$") -> list[str]:
    unknown = sorted(set(schema) - KEYWORDS)
    if unknown:
        return [f"{path}: the schema keyword {', '.join(unknown)} has no check in tools/site/check_dashboard.py"]
    errors: list[str] = []
    types = {"object": dict, "array": list, "string": str, "integer": int, "number": (int, float), "boolean": bool}
    kind = schema.get("type")
    if kind and (not isinstance(instance, types[kind]) or (kind in ("integer", "number") and isinstance(instance, bool))):
        return [f"{path}: expected {kind}"]
    if "const" in schema and instance != schema["const"]:
        errors.append(f"{path}: expected {schema['const']!r}")
    if "enum" in schema and instance not in schema["enum"]:
        errors.append(f"{path}: {instance!r} is not in the enum")
    if isinstance(instance, str):
        if "pattern" in schema and not re.search(schema["pattern"], instance):
            errors.append(f"{path}: {instance!r} does not match {schema['pattern']}")
        if len(instance) < schema.get("minLength", 0):
            errors.append(f"{path}: too short")
    if isinstance(instance, (int, float)) and "minimum" in schema and instance < schema["minimum"]:
        errors.append(f"{path}: below {schema['minimum']}")
    if isinstance(instance, dict):
        for key in schema.get("required", []):
            if key not in instance:
                errors.append(f"{path}: missing {key}")
        properties = schema.get("properties", {})
        for key, value in instance.items():
            if key in properties:
                errors += validate(value, properties[key], f"{path}.{key}")
            elif schema.get("additionalProperties") is False:
                errors.append(f"{path}: unexpected key {key}")
    if isinstance(instance, list) and "items" in schema:
        for index, item in enumerate(instance):
            errors += validate(item, schema["items"], f"{path}[{index}]")
    return errors


def summary_errors(report: dict) -> list[str]:
    errors = []
    for group in GROUPS:
        statuses = Counter(row["status"] for row in report[group])
        expected = {key: statuses[status] for status, key in SUMMARY_KEY_OF_STATUS.items()} | {"total": len(report[group])}
        summary = report["summary"][group]
        errors += [
            f"$.summary.{group}.{key}: {summary[key]}, but the {group} rows give {value}"
            for key, value in expected.items()
            if summary[key] != value
        ]
    return errors


def report_errors(report: object, schema: dict) -> list[str]:
    return validate(report, schema) or summary_errors(report)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--data", type=Path, default=ROOT / "site/data/latest.json")
    parser.add_argument("--schema", type=Path, default=ROOT / "site/data/dashboard.schema.json")
    args = parser.parse_args(argv)
    try:
        report = json.loads(args.data.read_text(encoding="utf-8"))
        schema = json.loads(args.schema.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        print(f"check_dashboard: {error}", file=sys.stderr)
        return 1
    errors = report_errors(report, schema)
    for error in errors:
        print(f"check_dashboard: {args.data.name}: {error}", file=sys.stderr)
    if not errors:
        print(f"check_dashboard: {args.data.name} matches {args.schema.name} and its summary counts")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
