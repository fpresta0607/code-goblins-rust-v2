import unittest

import test_install_development as fixtures


INSTALL = fixtures.INSTALL
PREVIOUS = "a" * 40
OFFERED = "b" * 40


class InstalledUpdateTests(unittest.TestCase):
    def setUp(self):
        self.fixture = fixtures.InstallerTests()
        self.addCleanup(self.fixture.doCleanups)
        self.fixture.setUp()
        self.root = self.fixture.installs
        previous = self.fixture.package(PREVIOUS)
        self.previous_signature = previous[-1]
        INSTALL.install(self.root, *previous)
        INSTALL.select(self.root, PREVIOUS)

    def test_incomplete_download_and_wrong_signature_preserve_selection(self):
        for failure in ("interrupted", "wrong signature"):
            with self.subTest(failure=failure):
                package = self.fixture.package(OFFERED if failure == "interrupted" else "c" * 40)
                if failure == "interrupted":
                    with package[0].open("r+b") as download:
                        download.truncate(32)
                else:
                    package = (*package[:-1], self.previous_signature)

                with self.assertRaises(ValueError):
                    INSTALL.install(self.root, *package)

                self.assertEqual(INSTALL.status(self.root)["installed"], [PREVIOUS])
                self.assertEqual(INSTALL.status(self.root)["selected"], PREVIOUS)
                self.assertFalse(list(self.root.glob(".stage-*")))

    def test_rollback_rechecks_the_entire_previous_install_before_selection(self):
        INSTALL.install(self.root, *self.fixture.package(OFFERED))
        INSTALL.select(self.root, OFFERED)
        page = self.root / "versions" / PREVIOUS / "web" / "index.html"
        original = page.read_bytes()
        page.write_bytes(b"changed")

        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            INSTALL.select(self.root, rollback=True)

        self.assertEqual(INSTALL.status(self.root)["selected"], OFFERED)
        page.write_bytes(original)
        restored = INSTALL.select(self.root, rollback=True)
        self.assertEqual(restored["selected"], PREVIOUS)
        self.assertEqual(restored["previous"], OFFERED)
        self.assertEqual(INSTALL.select(self.root, PREVIOUS), restored)
