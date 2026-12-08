#!/usr/bin/env python3
import argparse
import re

IDENTITY = re.compile(r"Developer ID Application: (?P<name>.+) \((?P<team>[A-Z0-9]{10})\)")
COMPANY = "company"
INDIVIDUAL = "individual"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def signer_name(identity):
    match = IDENTITY.fullmatch(identity)
    require(match is not None,
            "the Mac signing identity must read exactly 'Developer ID Application: <name> (<10-character team ID>)'")
    name = match["name"]
    require(name == name.strip(), "the name in the Mac signing identity starts or ends with a space")
    return name


def signer(identity, publisher):
    require(publisher != "" and publisher == publisher.strip(), "the Windows publisher is empty or starts or ends with a space")
    return COMPANY if signer_name(identity) == publisher else INDIVIDUAL


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Print 'company' when the name inside a Developer ID Application identity is exactly the Windows "
                    "publisher, case included, and 'individual' when it names anyone else.")
    parser.add_argument("--identity", required=True)
    parser.add_argument("--publisher", required=True)
    args = parser.parse_args(argv)
    try:
        print(signer(args.identity, args.publisher))
    except ValueError as error:
        parser.exit(2, f"Signing identity refused: {error}\n")


if __name__ == "__main__":
    main()
