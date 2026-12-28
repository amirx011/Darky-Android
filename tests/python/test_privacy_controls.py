"""Static guards for lock-screen notification privacy and manifest policies."""

from __future__ import annotations

import pathlib
import unittest


ROOT = pathlib.Path(__file__).resolve().parents[2]


class PrivacyControlTests(unittest.TestCase):
    def test_message_notifications_are_private_with_redacted_public_version(self) -> None:
        source = (
            ROOT
            / "packaging/android/src/dev/darky/darky/DarkyNotifications.java"
        ).read_text(encoding="utf-8")
        self.assertIn("setVisibility(Notification.VISIBILITY_PRIVATE)", source)
        self.assertIn("setPublicVersion(publicBuilder.build())", source)
        self.assertIn('setContentTitle("Darky")', source)
        self.assertIn('setContentText("New terminal notification")', source)
        self.assertIn("setVisibility(Notification.VISIBILITY_PUBLIC)", source)
        # The sensitive title/body must not be copied into the public builder.
        public_start = source.index("Notification.Builder publicBuilder")
        public_end = source.index("builder.setPublicVersion", public_start)
        public_block = source[public_start:public_end]
        self.assertNotIn("safeTitle", public_block)
        self.assertNotIn("safeBody", public_block)

    def test_manifest_and_backup_rules_exclude_all_backup_domains(self) -> None:
        manifest = (ROOT / "packaging/android/AndroidManifest.xml").read_text(
            encoding="utf-8"
        )
        self.assertIn('android:allowBackup="false"', manifest)
        self.assertIn('android:dataExtractionRules="@xml/data_extraction_rules"', manifest)
        self.assertIn('android:fullBackupContent="@xml/backup_rules"', manifest)
        self.assertIn('android:usesCleartextTraffic="false"', manifest)
        extraction = (
            ROOT / "packaging/android/res/xml/data_extraction_rules.xml"
        ).read_text(encoding="utf-8")
        self.assertIn("<cloud-backup>", extraction)
        self.assertIn("<device-transfer>", extraction)
        self.assertNotIn("<include", extraction)


if __name__ == "__main__":
    unittest.main()
