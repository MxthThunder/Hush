//! Finds one-time codes ("Your OTP is 482913") in a notification, so the
//! card can offer a one-tap "Copy 482913" button.
//!
//! Only messages that talk about a code count (OTP, verification code,
//! passcode, PIN...). Amounts, phone numbers, years and dates are skipped.

const KEYWORDS: [&str; 16] = [
    "otp",
    "one time",
    "one-time",
    "verification",
    "verify",
    "code",
    "passcode",
    "password",
    "pin",
    "2fa",
    "two-factor",
    "two factor",
    "login",
    "log in",
    "sign in",
    "authentication",
];

/// Words that, right before a number, mean it is money or a count, not a code.
const NOT_BEFORE: [&str; 8] = ["rs", "rs.", "inr", "usd", "amt", "amount", "bal", "a/c"];

struct Cand {
    code: String,
    start: usize,
}

fn has_keyword(lower: &str) -> bool {
    KEYWORDS.iter().any(|k| {
        // whole word, so "pin" doesn't match "shopping"
        lower.match_indices(k).any(|(i, _)| {
            let before = lower[..i].chars().next_back();
            let after = lower[i + k.len()..].chars().next();
            !before.is_some_and(|c| c.is_alphanumeric()) && !after.is_some_and(|c| c.is_alphabetic())
        })
    })
}

/// Digit groups of 4 to 8 digits; "482 913" and "482-913" count as one code.
fn candidates(text: &str) -> Vec<Cand> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].1.is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        let mut code = String::new();
        let mut j = i;
        loop {
            while j < chars.len() && chars[j].1.is_ascii_digit() {
                code.push(chars[j].1);
                j += 1;
            }
            // one space or dash between two groups of 3-4 digits
            let joinable = j + 1 < chars.len()
                && (chars[j].1 == ' ' || chars[j].1 == '-')
                && chars[j + 1].1.is_ascii_digit()
                && (3..=4).contains(&code.len())
                && {
                    let mut k = j + 1;
                    while k < chars.len() && chars[k].1.is_ascii_digit() {
                        k += 1;
                    }
                    (3..=4).contains(&(k - j - 1))
                };
            if joinable {
                j += 1;
            } else {
                break;
            }
        }
        let prev = start.checked_sub(1).map(|p| chars[p].1);
        let next = chars.get(j).map(|c| c.1);
        let next2 = chars.get(j + 1).map(|c| c.1);
        // part of something else: 12.50, 3,000, +91..., 50%, 10:30, a1234b, ₹5000, $1234
        let glued_before = prev.is_some_and(|c| c.is_alphanumeric() || "+.,₹$€£/:".contains(c));
        let glued_after = next.is_some_and(|c| c.is_alphanumeric() || "%/:".contains(c))
            || (next.is_some_and(|c| c == '.' || c == ',') && next2.is_some_and(|c| c.is_ascii_digit()));
        let start_byte = chars[start].0;
        let before_word = text[..start_byte].trim_end().rsplit(|c: char| c.is_whitespace()).next().unwrap_or("").to_ascii_lowercase();
        let money = NOT_BEFORE.contains(&before_word.as_str());
        let year = code.len() == 4 && (code.starts_with("19") || code.starts_with("20"));
        if (4..=8).contains(&code.len()) && !glued_before && !glued_after && !money && !year {
            out.push(Cand { code, start: start_byte });
        }
        i = j.max(i + 1);
    }
    out
}

/// The code in a notification, if it has one.
pub fn find(title: &str, body: &str) -> Option<String> {
    let text = format!("{title}\n{body}");
    let lower = text.to_lowercase();
    if !has_keyword(&lower) {
        return None;
    }
    let cands = candidates(&text);
    if cands.is_empty() {
        return None;
    }
    // Prefer the number closest after a keyword ("OTP is 482913", "code: 4829").
    let kw_pos: Vec<usize> = KEYWORDS.iter().flat_map(|k| lower.match_indices(k).map(|(i, _)| i)).collect();
    let best = cands
        .iter()
        .min_by_key(|c| {
            let after = kw_pos.iter().filter(|&&k| k <= c.start).map(|&k| c.start - k).min();
            let before = kw_pos.iter().filter(|&&k| k > c.start).map(|&k| k - c.start + 200).min();
            after.or(before).unwrap_or(usize::MAX)
        })?;
    Some(best.code.clone())
}

#[cfg(test)]
mod tests {
    use super::find;

    #[test]
    fn codes() {
        let yes = [
            ("Messages", "482913 is your OTP for login. Do not share it with anyone.", "482913"),
            ("HDFC Bank", "OTP for txn of Rs 2,499.00 at AMAZON is 704215. Valid for 5 mins.", "704215"),
            ("Google", "G-482913 is your Google verification code.", "482913"),
            ("WhatsApp", "Your WhatsApp code: 123-456", "123456"),
            ("Swiggy", "Use 4821 as your login code", "4821"),
            ("Microsoft", "Security code: 9035 1172", "90351172"),
            ("Phone Link", "Your one-time password is 55823 (valid 10 min)", "55823"),
            ("Bank", "Dear customer, INR 5000 debited. OTP 7731 for card verification.", "7731"),
            ("Discord", "Your verification code is 830 221", "830221"),
        ];
        for (t, b, want) in yes {
            assert_eq!(find(t, b).as_deref(), Some(want), "{b}");
        }
        let no = [
            ("Priya", "Are you coming tonight? We're meeting at 7 near gate 2"),
            ("Amazon", "Your order of Rs 1299 has shipped"),
            ("Calendar", "Exam on 18/12/2026 at 10:30"),
            ("Friend", "call me on +91 9876543210"),
            ("Shop", "Use code SAVE20 for 20% off"),
            ("Bank", "Your PIN was changed in 2026"),
            ("Mail", "Shopping list: 1234 apples"),
        ];
        for (t, b) in no {
            assert_eq!(find(t, b), None, "{b}");
        }
    }
}
