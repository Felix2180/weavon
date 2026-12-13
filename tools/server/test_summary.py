import unittest

from summary import SummaryError, summarize

DEEP = "e2e/json-reader/nesting/deep#e2e:native"
FLAT = "e2e/json-reader/nesting/flat#e2e:native"
PLAIN = "e2e/markdown-reader/lists/tight#e2e:html"
DELIBERATE = [f"{transport}/{DEEP}/json" for transport in ("http", "cgi")]
RELEASE = "release"
ORACLE = "oracle"
PREVIOUS = {"deliberateGroups": [{"id": "I-SERVER-04", "reason": "The server nesting limit.", "unitIds": DELIBERATE}]}


def report(statuses, selected=None):
    units = [{"id": unit, "status": status} for unit, status in statuses]
    return {"selected": selected, "conversion_timeout": 30, "planned": sorted({unit for unit, _ in statuses}), "units": units}


def matrix(**changes):
    statuses = {f"{transport}/{request}": "pass"
                for transport in ("http", "cgi")
                for request in (f"{DEEP}/json", f"{FLAT}/json", f"{PLAIN}/json", "version", "batch")}
    statuses["cli/--version"] = "pass"
    statuses.update(changes)
    return list(statuses.items())


def summary(statuses, **kwargs):
    return summarize(report(statuses, **kwargs), PREVIOUS, RELEASE, ORACLE, "test run")


class GenuineMatchesTest(unittest.TestCase):
    def test_a_deliberate_difference_keeps_its_group_check_and_contract_from_the_pass_count(self) -> None:
        statuses = matrix(**{unit: "fail" for unit in DELIBERATE}, **{"cli/--version": "fail"})
        previous = {"deliberateGroups": [*PREVIOUS["deliberateGroups"],
                                         {"id": "I-CLI-09", "reason": "The version text.", "unitIds": ["cli/--version"]}]}
        result = summarize(report(statuses), previous, RELEASE, ORACLE, "test run")
        self.assertEqual((result["parityGroups"], result["parityGroupsPass"], result["parityGroupsPassOrDeliberate"]), (3, 1, 3))
        self.assertEqual((result["checks"], result["checksPass"], result["checksPassOrDeliberate"]), (7, 4, 7))
        self.assertEqual((result["contractCases"], result["contractCasesPass"], result["contractCasesPassOrDeliberate"]), (5, 4, 5))
        self.assertEqual((result["matrixEqual"], result["matrixTotal"], result["deliberate"]), (8, 11, 3))
        self.assertEqual([group["unitIds"] for group in result["deliberateGroups"]], [sorted(DELIBERATE), ["cli/--version"]])

    def test_a_matrix_with_no_difference_passes_each_group(self) -> None:
        result = summary(matrix())
        self.assertEqual((result["parityGroupsPass"], result["checksPass"], result["contractCasesPass"]), (3, 7, 5))
        self.assertEqual(result["deliberateGroups"], [])
        self.assertEqual(result["conversionTimeout"], 30)

    def test_an_unstable_result_is_not_comparable_and_its_group_does_not_pass(self) -> None:
        result = summary(matrix(**{f"http/{FLAT}/json": "unstable"}))
        self.assertEqual((result["matrixTotal"], result["notComparable"]), (10, 1))
        self.assertEqual((result["parityGroups"], result["parityGroupsPass"]), (3, 2))
        self.assertEqual((result["checks"], result["checksPass"]), (7, 6))


class StopTest(unittest.TestCase):
    def test_one_failure_that_no_group_names_stops_the_tool(self) -> None:
        with self.assertRaisesRegex(SummaryError, rf"^no deliberate group names these differing units \(1 in all\): cgi/{PLAIN}/json$"):
            summary(matrix(**{f"cgi/{PLAIN}/json": "fail"}))

    def test_a_repeated_unit_stops_the_tool(self) -> None:
        statuses = matrix()
        with self.assertRaisesRegex(SummaryError, r"^these units have more than one result \(1 in all\): http/batch$"):
            summary([*statuses, ("http/batch", "pass")])

    def test_a_planned_unit_with_no_result_stops_the_tool(self) -> None:
        planned = report(matrix())
        planned["units"] = [row for row in planned["units"] if row["id"] != "cgi/version"]
        with self.assertRaisesRegex(SummaryError, r"^these units are not both planned and measured \(1 in all\): cgi/version$"):
            summarize(planned, PREVIOUS, RELEASE, ORACLE, "test run")

    def test_a_result_that_was_not_planned_stops_the_tool(self) -> None:
        unplanned = report(matrix())
        unplanned["planned"].remove("http/version")
        with self.assertRaisesRegex(SummaryError, r"^these units are not both planned and measured \(1 in all\): http/version$"):
            summarize(unplanned, PREVIOUS, RELEASE, ORACLE, "test run")

    def test_a_filtered_run_stops_the_tool(self) -> None:
        with self.assertRaisesRegex(SummaryError, "filtered run \\('json-reader'\\)"):
            summary(matrix(), selected="json-reader")


if __name__ == "__main__":
    unittest.main()
