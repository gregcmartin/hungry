import re
import unittest

from hungry_scraper import util
from hungry_scraper.sources import actual_price, reddit, uber_eats, yelp


class UtilTests(unittest.TestCase):
    def test_price_rating_and_eta_parsing(self):
        self.assertEqual(util.parse_price_text("$12.99"), 12.99)
        self.assertEqual(util.parse_price_text("Free delivery"), 0.0)
        self.assertEqual(util.parse_price_text("$1,234.50"), 1234.5)
        self.assertEqual(util.parse_money_field({"formattedAmount": "$3.49"}), 3.49)
        self.assertEqual(util.parse_money_field([{"price": "8.75"}]), 8.75)
        self.assertEqual(util.parse_rating("4.6"), 4.6)
        self.assertAlmostEqual(util.parse_rating(46), 4.6)
        self.assertEqual(util.parse_eta_minutes("25–35 min"), 30)
        self.assertEqual(util.parse_eta_minutes({"text": "18-24 min"}), 21)
        self.assertEqual(util.parse_count("(1,204)"), 1204)

    def test_name_similarity_and_url_decode(self):
        self.assertGreater(util.name_similarity("Joe's Pizza", "Joes Pizza"), 0.6)
        self.assertEqual(
            util.decode_duckduckgo_url(
                "//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fmenu"
            ),
            "https://example.com/menu",
        )


class UberEatsParserTests(unittest.TestCase):
    def test_store_extraction_from_blobs(self):
        blobs = [
            {
                "__typename": "Store",
                "title": "Joe's Pizza",
                "slug": "joes-pizza",
                "uuid": "abc123",
                "rating": {"value": 4.6, "count": 321},
                "etaRange": {"text": "25–35 min"},
                "deliveryFee": {"formattedAmount": "$1.99"},
                "promo": "20% off $25+",
                "priceBucket": "$$",
            }
        ]
        scored = uber_eats._parse_stores_from_blobs(blobs)
        self.assertEqual(len(scored), 1)
        store = scored[0][1]
        self.assertEqual(store["name"], "Joe's Pizza")
        self.assertEqual(
            store["url"], "https://www.ubereats.com/store/joes-pizza/abc123"
        )
        self.assertEqual(store["rating"], 4.6)
        self.assertEqual(store["review_count"], 321)
        self.assertEqual(store["delivery_fee"], 1.99)
        self.assertEqual(store["eta_minutes"], 30)
        self.assertEqual(store["promo"], "20% off $25+")

    def test_menu_item_extraction_and_dedupe(self):
        blobs = [
            {
                "title": "Joes Pizza Store",
                "slug": "joes-pizza",
                "rating": 4.6,
                "reviewCount": 300,
                "deliveryFee": "$1.99",
            },
            {
                "__typename": "UberEatsMenuItem",
                "title": "Margherita Pizza",
                "description": "Fresh mozzarella and basil",
                "price": {"formattedAmount": "$16.00"},
                "rating": 4.7,
                "section": {"title": "Pizzas"},
            },
            {
                "__typename": "UberEatsMenuItem",
                "title": "Garlic Knots (6)",
                "description": "Buttery and garlicky",
                "priceCents": 799,
            },
        ]
        items = uber_eats._parse_menu_from_blobs(blobs)
        self.assertEqual(len(items), 2)
        names = {item["name"]: item for item in items}
        self.assertEqual(names["Margherita Pizza"]["price"], 16.0)
        self.assertEqual(names["Margherita Pizza"]["section"], "Pizzas")
        self.assertEqual(names["Garlic Knots (6)"]["price"], 7.99)
        deduped = uber_eats._normalize_menu_items(items + items)
        self.assertEqual(len(deduped), 2)


class YelpParserTests(unittest.TestCase):
    def test_business_and_review_extraction(self):
        biz_blob = {
            "name": "Joe's Pizza",
            "rating": 4.5,
            "reviewCount": 412,
            "price": "$$",
            "alias": "joes-pizza-springfield",
        }
        scored = yelp._parse_businesses([biz_blob])
        self.assertEqual(len(scored), 1)
        biz = scored[0][1]
        self.assertEqual(biz["url"], "https://www.yelp.com/biz/joes-pizza-springfield")
        self.assertEqual(biz["rating"], 4.5)

        review_long = (
            "The Margherita pizza at Joe's Pizza is fantastic. Crispy crust, "
            "fresh basil and it arrived hot and fast through delivery."
        )
        reviews = yelp._extract_reviews_from_blobs(
            [
                {
                    "comment": review_long,
                    "rating": 5,
                    "author": {"name": "Sam T."},
                }
            ]
        )
        self.assertEqual(len(reviews), 1)
        self.assertEqual(reviews[0]["score"], 5.0)
        self.assertEqual(reviews[0]["author"], "Sam T.")
        self.assertEqual(yelp._extract_business({"name": "J", "comment": "x"}), None)


class RedditParserTests(unittest.TestCase):
    def test_search_payload_and_comments(self):
        payload = {
            "data": {
                "children": [
                    {
                        "data": {
                            "title": "Best pizza in Springfield",
                            "selftext": "Joe's is great",
                            "permalink": "/r/Springfield/comments/abc/joes/",
                            "subreddit": "Springfield",
                            "score": 55,
                            "author": "atxfoodie",
                        }
                    }
                ]
            }
        }
        posts = reddit._flatten_posts(payload)
        self.assertEqual(len(posts), 1)
        self.assertIn("Best pizza in Springfield", posts[0]["text"])
        self.assertEqual(posts[0]["url"], "https://www.reddit.com/r/Springfield/comments/abc/joes/")
        self.assertEqual(posts[0]["score"], 55.0)

        comments_payload = [
            {"data": {}},
            {
                "data": {
                    "children": [
                        {
                            "data": {
                                "body": "Love the Margherita at Joe's, crust is great.",
                                "score": 12,
                                "author": "hungrystudent",
                                "replies": "",
                            }
                        },
                        {"data": {"body": "[deleted]", "author": "x"}},
                        {"data": {"body": "Buy crypto now", "author": "AutoModerator"}},
                    ]
                }
            },
        ]
        comments = reddit._comments_from_payload(comments_payload)
        self.assertEqual(len(comments), 1)
        self.assertEqual(comments[0]["score"], 12.0)


class ActualPriceTests(unittest.TestCase):
    def test_price_mentions_near_dish(self):
        text = (
            "Dinner Menu. Margherita Pizza $16.00 Fresh mozzarella, basil, tomato sauce. "
            "Pepperoni Pizza $18.50. Caesar Salad $9.00."
        )
        mentions = actual_price.extract_price_mentions(text, "Margherita Pizza")
        self.assertTrue(mentions)
        self.assertEqual(mentions[0]["price"], 16.0)
        self.assertIn("Margherita", mentions[0]["snippet"])
        self.assertEqual(actual_price.extract_price_mentions(text, "Sushi Burrito"), [])

    def test_structured_json_ld_prices(self):
        blobs = [
            {
                "@type": "MenuItem",
                "name": "Margherita Pizza",
                "offers": {"@type": "Offer", "price": "15.50"},
            }
        ]
        self.assertEqual(actual_price._structured_prices(blobs, "Margherita Pizza"), [15.5])

    def test_rank_results_excludes_aggregators_and_prefers_official(self):
        results = [
            {"title": "Joe's Pizza on Uber Eats", "url": "https://www.ubereats.com/store/joes", "snippet": ""},
            {"title": "Joe's Pizza Yelp", "url": "https://www.yelp.com/biz/joes", "snippet": ""},
            {"title": "Joe's Pizza - Official Menu", "url": "https://joespizza.example.com/menu", "snippet": ""},
        ]
        ranked = actual_price._rank_results(results, "Joe's Pizza")
        urls = [result["url"] for result in ranked]
        self.assertEqual(urls, ["https://joespizza.example.com/menu", ])


if __name__ == "__main__":
    unittest.main()
