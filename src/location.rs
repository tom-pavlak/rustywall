use std::str::FromStr;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
}

impl Location {
    pub fn new(latitude: f64, longitude: f64) -> Option<Self> {
        ((-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude)).then_some(
            Self {
                latitude,
                longitude,
            },
        )
    }
}

impl FromStr for Location {
    type Err = ();

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let (latitude, longitude) = input.split_once(',').ok_or(())?;
        let latitude = latitude.trim().parse().map_err(|_| ())?;
        let longitude = longitude.trim().parse().map_err(|_| ())?;
        Self::new(latitude, longitude).ok_or(())
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct PostalCode {
    pub code: String,
    pub country: String,
}

impl PostalCode {
    pub fn parse(code: &str, country: &str) -> Result<Self, &'static str> {
        let country = country.trim().to_ascii_uppercase();
        if country.len() != 2 || !country.bytes().all(|byte| byte.is_ascii_uppercase()) {
            return Err("Enter a two-letter country code for the postal code.");
        }
        let code = code
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_uppercase();
        if country == "US" {
            if code.len() != 5 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err("Enter a five-digit US ZIP code or valid latitude and longitude.");
            }
        } else if !(2..=16).contains(&code.len())
            || !code
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'-'))
            || !code.bytes().any(|byte| byte.is_ascii_alphanumeric())
        {
            return Err("Enter a postal code using letters, numbers, spaces, or hyphens.");
        }
        Ok(Self { code, country })
    }

    pub fn matches(&self, candidate: &str) -> bool {
        let parts = |byte: &u8| !matches!(byte, b' ' | b'-');
        self.code.bytes().filter(parts).eq(candidate
            .bytes()
            .filter(parts)
            .map(|byte| byte.to_ascii_uppercase()))
    }

    pub fn area(&self) -> Option<Self> {
        let compact: String = self
            .code
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .collect();
        let length = match (self.country.as_str(), compact.len()) {
            ("CA", 6)
                if compact.bytes().enumerate().all(|(i, byte)| {
                    if i % 2 == 0 {
                        byte.is_ascii_uppercase()
                    } else {
                        byte.is_ascii_digit()
                    }
                }) =>
            {
                3
            }
            ("GB", 5..=7) => {
                let length = compact.len() - 3;
                let (outward, inward) = compact.split_at(length);
                if !outward.bytes().any(|byte| byte.is_ascii_digit())
                    || !inward.as_bytes()[0].is_ascii_digit()
                    || !inward.as_bytes()[1..].iter().all(u8::is_ascii_uppercase)
                {
                    return None;
                }
                length
            }
            ("NL", 6)
                if compact.as_bytes()[..4].iter().all(u8::is_ascii_digit)
                    && compact.as_bytes()[4..].iter().all(u8::is_ascii_uppercase) =>
            {
                4
            }
            _ => return None,
        };
        Some(Self {
            code: compact[..length].to_owned(),
            country: self.country.clone(),
        })
    }
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct PostalLocation {
    #[serde(flatten)]
    pub postal: PostalCode,
    pub name: String,
}
