use crate::models::*;
use std::collections::HashSet;

pub fn normalize_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\'' || ch == '’' || ch == '`' {
            continue;
        }
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        } else {
            out.push(' ');
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn name_similarity(a: &str, b: &str) -> f64 {
    let na = normalize_text(a);
    let nb = normalize_text(b);
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na == nb {
        return 1.0;
    }
    if na.contains(&nb) || nb.contains(&na) {
        let short = na.len().min(nb.len()) as f64;
        let long = na.len().max(nb.len()) as f64;
        return 0.7 + 0.25 * (short / long.max(1.0));
    }
    let ta: HashSet<&str> = na.split(' ').collect();
    let tb: HashSet<&str> = nb.split(' ').collect();
    let intersection = ta.intersection(&tb).count() as f64;
    let union = ta.union(&tb).count() as f64;
    if union == 0.0 {
        0.0
    } else {
        intersection / union * 0.8
    }
}

#[derive(Debug, Default)]
pub struct Collected {
    pub restaurants: Vec<Restaurant>,
    pub menus: Vec<MenuItem>,
    pub reviews: Vec<ReviewDigest>,
    pub price_checks: Vec<ActualPriceResult>,
}

impl Collected {
    pub fn add_restaurants(&mut self, incoming: Vec<Restaurant>) {
        for restaurant in incoming {
            if restaurant.name.trim().is_empty() {
                continue;
            }
            if let Some(existing) = self
                .restaurants
                .iter_mut()
                .find(|r| name_similarity(&r.name, &restaurant.name) > 0.92)
            {
                if existing.url.is_empty() && !restaurant.url.is_empty() {
                    existing.url = restaurant.url;
                }
                if existing.rating.is_none() {
                    existing.rating = restaurant.rating;
                }
                if existing.review_count.is_none() {
                    existing.review_count = restaurant.review_count;
                }
                if existing.delivery_fee.is_none() {
                    existing.delivery_fee = restaurant.delivery_fee;
                }
                if existing.eta_minutes.is_none() {
                    existing.eta_minutes = restaurant.eta_minutes;
                }
                if existing.promo.is_none() {
                    existing.promo = restaurant.promo;
                }
                if existing.price_bucket.is_none() {
                    existing.price_bucket = restaurant.price_bucket;
                }
            } else {
                self.restaurants.push(restaurant);
            }
        }
    }

    pub fn has_menu_for(&self, url: &str) -> Option<Vec<MenuItem>> {
        if url.is_empty() {
            return None;
        }
        let items: Vec<MenuItem> = self
            .menus
            .iter()
            .filter(|item| item.restaurant_url == url && item.price > 0.0)
            .cloned()
            .collect();
        if items.is_empty() { None } else { Some(items) }
    }

    pub fn add_menu(&mut self, restaurant: &str, url: &str, mut items: Vec<MenuItem>) -> usize {
        let mut added = 0;
        for item in items.iter_mut() {
            if item.restaurant.trim().is_empty() {
                item.restaurant = restaurant.to_string();
            }
            if item.restaurant_url.is_empty() {
                item.restaurant_url = url.to_string();
            }
            if item.name.trim().is_empty() || item.price <= 0.0 {
                continue;
            }
            let duplicate = self.menus.iter().any(|existing| {
                name_similarity(&existing.restaurant, &item.restaurant) > 0.8
                    && normalize_text(&existing.name) == normalize_text(&item.name)
                    && (existing.price - item.price).abs() < 0.005
            });
            if !duplicate {
                self.menus.push(item.clone());
                added += 1;
            }
        }
        added
    }

    pub fn add_review(&mut self, digest: ReviewDigest) {
        if let Some(existing) = self
            .reviews
            .iter_mut()
            .find(|r| name_similarity(&r.restaurant, &digest.restaurant) > 0.8)
        {
            *existing = digest;
        } else {
            self.reviews.push(digest);
        }
    }

    pub fn add_price_check(&mut self, result: ActualPriceResult) {
        if let Some(existing) = self.price_checks.iter_mut().find(|p| {
            name_similarity(&p.restaurant, &result.restaurant) > 0.8
                && name_similarity(&p.dish, &result.dish) > 0.6
        }) {
            *existing = result;
        } else {
            self.price_checks.push(result);
        }
    }

    pub fn best_restaurant(&self, name: &str) -> Option<&Restaurant> {
        self.restaurants
            .iter()
            .map(|r| (name_similarity(&r.name, name), r))
            .filter(|(score, _)| *score >= 0.55)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, r)| r)
    }

    pub fn best_item(&self, restaurant: &str, dish: &str) -> Option<&MenuItem> {
        self.menus
            .iter()
            .filter(|item| item.price > 0.0)
            .map(|item| {
                let restaurant_score = name_similarity(&item.restaurant, restaurant);
                let dish_score = name_similarity(&item.name, dish);
                let combined = if restaurant_score >= 0.55 {
                    dish_score
                } else {
                    dish_score * 0.5
                };
                (combined, item)
            })
            .filter(|(score, _)| *score >= 0.62)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, item)| item)
    }

    pub fn best_review(&self, restaurant: &str) -> Option<&ReviewDigest> {
        self.reviews
            .iter()
            .map(|r| (name_similarity(&r.restaurant, restaurant), r))
            .filter(|(score, _)| *score >= 0.55)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, r)| r)
    }

    pub fn price_guess(&self, restaurant: &str, dish: &str) -> Option<(f64, Option<String>)> {
        let (_score, check) = self
            .price_checks
            .iter()
            .map(|p| {
                let combined =
                    name_similarity(&p.restaurant, restaurant) * name_similarity(&p.dish, dish);
                (combined, p)
            })
            .filter(|(score, _)| *score >= 0.4)
            .max_by(|a, b| a.0.total_cmp(&b.0))?;
        let price = check.actual_price_guess.filter(|p| *p > 0.0)?;
        Some((price, check.source_url.clone()))
    }

    pub fn counts(&self) -> (usize, usize, usize, usize) {
        (
            self.restaurants.len(),
            self.menus.len(),
            self.reviews.len(),
            self.price_checks.len(),
        )
    }
}
