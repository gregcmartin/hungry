use hungry::collected::{Collected, name_similarity};
use hungry::models::*;
use hungry::ranking::*;

fn pricing() -> Pricing {
    Pricing {
        tax_pct: 8.25,
        service_fee_pct: 15.0,
        default_delivery_fee: 3.99,
    }
}

fn sample_collected() -> Collected {
    let mut collected = Collected::default();
    let mut restaurants = Vec::new();
    let mut menus = Vec::new();
    for index in 0..12 {
        let name = format!("Test Kitchen {index}");
        let url = format!("https://www.ubereats.com/store/test-kitchen-{index}");
        restaurants.push(Restaurant {
            name: name.clone(),
            url: url.clone(),
            rating: Some(4.2 + (index as f64) * 0.05),
            review_count: Some(500 + index as u32),
            delivery_fee: Some(if index % 2 == 0 { 0.0 } else { 2.99 }),
            eta_minutes: Some(30),
            promo: if index % 3 == 0 {
                Some("20% off $25+".to_string())
            } else {
                None
            },
            price_bucket: Some("$$".to_string()),
            categories: vec!["Pizza".to_string()],
        });
        for dish_index in 0..3 {
            menus.push(MenuItem {
                restaurant: name.clone(),
                restaurant_url: url.clone(),
                name: format!("Dish {dish_index}"),
                description: Some("Tasty test dish".to_string()),
                price: 12.0 + dish_index as f64 * 3.0 + index as f64 * 0.25,
                currency: "USD".to_string(),
                rating: Some(4.4),
                item_id: None,
                section: None,
            });
        }
    }
    collected.add_restaurants(restaurants);
    for item in menus {
        collected.add_menu(
            &item.restaurant.clone(),
            &item.restaurant_url.clone(),
            vec![item],
        );
    }
    collected.add_review(ReviewDigest {
        restaurant: "Test Kitchen 0".to_string(),
        yelp_rating: Some(4.8),
        yelp_review_count: Some(900),
        yelp_price: Some("$$".to_string()),
        yelp_url: Some("https://www.yelp.com/biz/test-kitchen-0".to_string()),
        yelp_reviews: vec![ReviewSnippet {
            source: "yelp".to_string(),
            text: "Great pizza".to_string(),
            score: Some(5.0),
            url: None,
            author: Some("Alex".to_string()),
        }],
        reddit_posts: vec![ReviewSnippet {
            source: "reddit/r/Springfield".to_string(),
            text: "Best value".to_string(),
            score: Some(42.0),
            url: Some("https://reddit.com/r/Springfield/comments/1".to_string()),
            author: None,
        }],
        note: None,
    });
    collected
}

#[test]
fn apostrophes_do_not_block_name_matching() {
    assert!(name_similarity("Joe's Pizza", "Joes Pizza") > 0.99);
    assert!(name_similarity("Matt's El Rancho", "Matts El Rancho") > 0.99);
    assert!(name_similarity("Joe's Pizza", "Via 313 Pizza") < 0.5);
}

#[test]
fn quality_combines_available_signals_and_renormalizes() {
    let all = compute_quality(Some(4.5), Some(8.0), Some(4.5));
    assert!((all - 8.7).abs() < 0.001, "got {all}");
    let only_yelp = compute_quality(Some(4.5), None, None);
    assert!((only_yelp - 9.0).abs() < 0.001, "got {only_yelp}");
    let clamped = compute_quality(None, Some(99.0), None);
    assert!((clamped - 10.0).abs() < 0.001, "got {clamped}");
    assert!((compute_quality(None, None, None) - 5.0).abs() < 0.001);
}

#[test]
fn price_breakdown_always_adds_exactly_one_dollar_tip() {
    let breakdown = price_breakdown(20.0, Some(2.99), pricing());
    assert_eq!(breakdown.tax, 1.65);
    assert_eq!(breakdown.service_fee, 3.0);
    assert_eq!(breakdown.delivery_fee, 2.99);
    assert_eq!(breakdown.tip, 1.0);
    assert_eq!(breakdown.total, 28.64);

    let fallback = price_breakdown(10.0, None, pricing());
    assert_eq!(fallback.delivery_fee, 3.99);
    assert_eq!(fallback.tip, 1.0);
    for advertised in [5.0, 12.34, 19.99, 55.55] {
        let b = price_breakdown(advertised, Some(1.5), pricing());
        assert_eq!(b.tip, 1.0);
        let expected =
            round_money(b.advertised_price + b.delivery_fee + b.tax + b.service_fee + 1.0);
        assert_eq!(b.total, expected);
    }
}

#[test]
fn ranks_by_quality_per_delivered_dollar_and_fills_to_ten() {
    let collected = sample_collected();
    let inputs = vec![
        CandidateInput {
            restaurant: "Test Kitchen 0".to_string(),
            dish: "Dish 0".to_string(),
            reddit_quality: Some(9.0),
            review_summary: Some("Raved about on Reddit.".to_string()),
            why: Some("Cheap, fast, loved.".to_string()),
            actual_price: Some(10.0),
            actual_price_source: Some("https://example.com/menu".to_string()),
            advertised_price: None,
            restaurant_url: None,
            yelp_rating: None,
            yelp_reviews: None,
            platform_rating: None,
            delivery_fee: None,
        },
        CandidateInput {
            restaurant: "Test Kitchen 1".to_string(),
            dish: "Dish 2".to_string(),
            reddit_quality: Some(6.0),
            review_summary: Some("Fine.".to_string()),
            why: Some("Solid option.".to_string()),
            actual_price: None,
            actual_price_source: None,
            advertised_price: None,
            restaurant_url: None,
            yelp_rating: None,
            yelp_reviews: None,
            platform_rating: None,
            delivery_fee: None,
        },
        CandidateInput {
            restaurant: "Test Kitchen 2".to_string(),
            dish: "Dish 1".to_string(),
            reddit_quality: Some(4.0),
            review_summary: None,
            why: None,
            actual_price: None,
            actual_price_source: None,
            advertised_price: None,
            restaurant_url: None,
            yelp_rating: None,
            yelp_reviews: None,
            platform_rating: None,
            delivery_fee: None,
        },
        // duplicate should be ignored
        CandidateInput {
            restaurant: "Test Kitchen 0".to_string(),
            dish: "Dish 0".to_string(),
            reddit_quality: Some(10.0),
            review_summary: None,
            why: None,
            actual_price: None,
            actual_price_source: None,
            advertised_price: None,
            restaurant_url: None,
            yelp_rating: None,
            yelp_reviews: None,
            platform_rating: None,
            delivery_fee: None,
        },
    ];

    let outcome = rank_options(&inputs, &collected, pricing());
    assert_eq!(outcome.options.len(), 10, "always 10 options");
    assert!(
        outcome
            .warnings
            .iter()
            .any(|warning| warning.starts_with("Auto-filled"))
    );
    assert!(
        outcome
            .warnings
            .iter()
            .any(|warning| warning.contains("duplicate"))
    );

    for (index, option) in outcome.options.iter().enumerate() {
        assert_eq!(option.rank, index + 1);
        assert_eq!(option.tip, 1.0);
        assert!(option.quality_score > 0.0 && option.quality_score <= 10.0);
        if index > 0 {
            assert!(
                outcome.options[index - 1].quality_per_dollar >= option.quality_per_dollar,
                "must be sorted descending by quality per dollar"
            );
        }
    }
    assert_eq!(outcome.options[0].restaurant, "Test Kitchen 0");
    assert_eq!(outcome.options[0].dish, "Dish 0");
    assert_eq!(outcome.options[0].review_summary, "Raved about on Reddit.");
    assert_eq!(outcome.options[0].actual_price, Some(10.0));
    assert!(outcome.options[0].price_markup_pct.unwrap() > 0.0);
    assert_eq!(outcome.options[0].value_index, 100.0);

    let unique: std::collections::HashSet<(String, String)> = outcome
        .options
        .iter()
        .map(|o| (o.restaurant.clone(), o.dish.clone()))
        .collect();
    assert_eq!(unique.len(), 10);
}

#[test]
fn markup_and_deal_notes_flag_price_differences() {
    let collected = sample_collected();
    let input = CandidateInput {
        restaurant: "Test Kitchen 0".to_string(),
        dish: "Dish 0".to_string(),
        reddit_quality: Some(8.0),
        review_summary: Some("Good".to_string()),
        why: Some("Value".to_string()),
        actual_price: Some(9.0),
        actual_price_source: Some("https://example.com/menu".to_string()),
        advertised_price: None,
        restaurant_url: None,
        yelp_rating: None,
        yelp_reviews: None,
        platform_rating: None,
        delivery_fee: None,
    };
    let outcome = rank_options(&[input], &collected, pricing());
    let option = &outcome.options[0];
    let advertised = option.advertised_price;
    let expected_markup = round1((advertised - 9.0) / 9.0 * 100.0);
    assert_eq!(option.price_markup_pct, Some(expected_markup));
    assert!(option.deal_notes.iter().any(|note| note.contains("markup")));
}

#[test]
fn auto_rank_fallback_produces_ten_ranked_options() {
    let collected = sample_collected();
    let outcome = auto_rank(&collected, pricing());
    assert_eq!(outcome.options.len(), 10);
    assert!(outcome.options.iter().all(|o| o.tip == 1.0));
    assert!(outcome.options.iter().all(|o| o.rank >= 1 && o.rank <= 10));
}

#[test]
fn fewer_than_ten_available_reports_warning() {
    let mut collected = Collected::default();
    collected.add_restaurants(vec![Restaurant {
        name: "Only Place".to_string(),
        url: "https://ubereats.com/store/only".to_string(),
        rating: Some(4.5),
        ..Default::default()
    }]);
    collected.add_menu(
        "Only Place",
        "https://ubereats.com/store/only",
        vec![
            MenuItem {
                restaurant: "Only Place".to_string(),
                restaurant_url: "https://ubereats.com/store/only".to_string(),
                name: "Dish A".to_string(),
                price: 12.0,
                ..Default::default()
            },
            MenuItem {
                restaurant: "Only Place".to_string(),
                restaurant_url: "https://ubereats.com/store/only".to_string(),
                name: "Dish B".to_string(),
                price: 15.0,
                ..Default::default()
            },
        ],
    );
    let outcome = auto_rank(&collected, pricing());
    assert_eq!(outcome.options.len(), 2);
    assert!(
        outcome
            .warnings
            .iter()
            .any(|warning| warning.contains("could not reach 10"))
    );
}

#[test]
fn apply_live_prices_recomputes_total_markup_and_notes() {
    let collected = sample_collected();
    let input = CandidateInput {
        restaurant: "Test Kitchen 0".to_string(),
        dish: "Dish 0".to_string(),
        reddit_quality: Some(8.0),
        review_summary: Some("Good".to_string()),
        why: Some("Value".to_string()),
        actual_price: Some(9.0),
        actual_price_source: Some("https://example.com/menu".to_string()),
        advertised_price: None,
        restaurant_url: None,
        yelp_rating: None,
        yelp_reviews: None,
        platform_rating: None,
        delivery_fee: None,
    };
    let mut outcome = rank_options(&[input], &collected, pricing());
    let option = &mut outcome.options[0];
    let old_total = option.total;
    assert_ne!(old_total, 0.0);
    apply_live_prices(
        option,
        25.0,
        Some(20.0),
        Some("https://example.com/menu".to_string()),
        pricing(),
    );
    assert_eq!(option.advertised_price, 25.0);
    assert_eq!(option.actual_price, Some(20.0));
    assert_eq!(option.price_markup_pct, Some(25.0));
    assert_eq!(option.tip, 1.0);
    let expected = price_breakdown(25.0, Some(option.delivery_fee), pricing());
    assert_eq!(option.total, expected.total);
    assert_eq!(option.tax, expected.tax);
    assert_eq!(option.service_fee, expected.service_fee);
    assert!(option.deal_notes.iter().any(|note| note.contains("markup")));
    let expected_ratio = round3(option.quality_score / expected.total);
    assert_eq!(option.quality_per_dollar, expected_ratio);
}
