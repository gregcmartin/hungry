import unittest

from hungry_scraper.order import OrderAssistant


class LoginSignalTests(unittest.TestCase):
    def test_logged_in_signals(self):
        signals = OrderAssistant._logged_in_signals
        # Signed in: on ubereats.com, not auth/login, no visible Log in / Sign up buttons.
        self.assertTrue(
            signals(
                "https://www.ubereats.com/feed?pl=abc",
                {"loginVisible": 0, "signedInHint": False, "authText": False},
            )
        )
        # Signed in with an explicit account/log-out hint even if header buttons linger.
        self.assertTrue(
            signals(
                "https://www.ubereats.com/",
                {"loginVisible": 2, "signedInHint": True, "authText": False},
            )
        )
        # Still on Uber's auth domain.
        self.assertFalse(
            signals(
                "https://auth.uber.com/v2/?next_url=x",
                {"loginVisible": 0, "signedInHint": False, "authText": False},
            )
        )
        # Logged-out Uber Eats page shows visible Log in / Sign up buttons.
        self.assertFalse(
            signals(
                "https://www.ubereats.com/",
                {"loginVisible": 2, "signedInHint": False, "authText": False},
            )
        )
        # Auth prompt text present.
        self.assertFalse(
            signals(
                "https://www.ubereats.com/",
                {"loginVisible": 0, "signedInHint": False, "authText": True},
            )
        )
        # Login route.
        self.assertFalse(
            signals(
                "https://www.ubereats.com/login",
                {"loginVisible": 0, "signedInHint": False, "authText": False},
            )
        )
        # Not on Uber Eats at all.
        self.assertFalse(signals("https://example.com/", {"loginVisible": 0}))

    def test_login_status_without_start_is_safe(self):
        assistant = OrderAssistant(headless=True)
        state = assistant.login_status()
        self.assertFalse(state["logged_in"])
        self.assertEqual(state["status"], "not_started")
        cancelled = assistant.login_cancel()
        self.assertFalse(cancelled["logged_in"])
        self.assertEqual(cancelled["status"], "cancelled")


if __name__ == "__main__":
    unittest.main()
