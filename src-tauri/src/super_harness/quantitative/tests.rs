use super::*;

// Independent examples vary actors, wording, order, values and unknowns.
// All output is derived from the input. Deliberately test minority cases
// such as a disappearing deficit or the other branch winning the race.
fn check(cases: &[(&str, &str)]) {
    for &(request, result) in cases {
        assert_eq!(solve(request).as_deref(), Some(result), "{request}");
        assert!(
            solve(&format!("{request} Explain in detail.")).is_none(),
            "{request}"
        );
    }
}

#[test]
fn inverse_and_mixture_prices() {
    check(&[
        ("A bus has 43 passengers. 3 drivers ride for free. Everyone else bought a $6 standard pass or a $11 premium pass. Revenue was $270. How many standard passes were purchased?", "34"),
        ("A diner combines tea at $17 per pound and $5 per pound to produce 12 pounds with an average price of $8 per pound. We already have 2 pounds of the cheaper tea and enough pricier tea. How many more lb of cheaper tea do we need?", "7"),
        ("A repair invoice contains a 10% discount off the parts subtotal and a fixed $16 charge. Total cost was $196. For five customers splitting equally, find the parts subtotal each? Use two decimal places.", "40.00"),
        ("Olivia sold 8 hats for $10 apiece. Materials cost $2 per hat. Broker took 10% of gross revenue and a fixed booking charge. Olivia retained $51 after all expenses. Find the booking charge? Answer only with a number.", "5"),
        ("Rental costs $4 and $8 per day with Gold and $16 and $3 per day with Silver. Find the least positive number of days at which Silver saves at least $8 over Gold?", "4")
    ]);
}

#[test]
fn dimensions_rates_and_posterior() {
    check(&[
        ("I want a 5 cm deep layer of sand across a 200 cm x 1 metre rectangular bed. Each bag holds 15 litres. I have 12 litres of sand. How many additional bags should I purchase?", "6"),
        ("The rectangular pond is 4 m x 3 m. A walkway 50 cm wide extends along all 4 sides outside the pond. Tiling costs $2 per square metre. How much does tiling the whole walkway cost?", "16"),
        ("Our van consumes 5 litres per 40 km in traffic and 3 litres per 60 km on motorways. The 120 km drive has 40 km in traffic and the remainder on motorways. How many litres must we start with to finish with 2 litres remaining? Give 1 decimal place.","11.0"),
        ("On the map with scale 1:50000, a river measures 12 cm. We travel the first 2/3 of the way at 8 km/h and the balance at 4 km/h. How many minutes does the entire journey take?","60"),
        ("Each part is assigned to exactly one of two lines. Alpha handles 30% of parts and rejects 10% of parts it handles. Beta handles 70% of parts and rejects 5% of its parts. What fraction of rejected parts were assigned to Beta? Return a reduced fraction.", "7/13")
    ]);
}

#[test]
fn populations_and_rounding() {
    check(&[
        ("A box holds clips and pins in the ratio 8:6. When 5 pins are added and 3 clips are taken away, the two amounts are equal. How many clips were there initially?", "32"),
        ("Four readings had a mean of 20 seconds. A value was entered as 18 seconds instead of 28 seconds. An additional reading was 35 seconds. Find the new average in seconds?", "25"),
        ("40 students visited at least one of 3 sites. Counts for sites were 14, 18, and 20. Three students visited all three. How many students visited exactly two sites?", "6"),
        ("Choose a 4-member team out of 3 guards and 5 guides. It must contain at least 1 from each pool. Two specific guides cannot work together. How many distinct teams can be formed?", "53"),
        ("We have 34 sheets. Each 4-page document is printed single-sided. I need a note on its own sheet per each batch of three documents, including the last incomplete batch. What is the largest number of documents we can print?", "7"),
        ("From 20 to 40 workers registered. Creating teams of 4 leaves 3 over. Forming groups of 7 leaves two workers remaining. How many workers registered?", "23"),
    ]);
}

#[test]
fn schedules_and_rates() {
    check(&[
        ("My watch was set correctly at 22:45. The watch loses 30 seconds per real hour. When it shows 00:44, what is the real time? Use HH:MM.", "00:45"),
        ("Ferries leave every 12 minutes from pier a starting at 08:00 and every 15 minutes from pier b starting at 08:06. Both services operate all day. When after 09:00 do ferries first leave together?", "09:36"),
        ("Buses depart at 07:00, every 20 minutes. We take 7 minutes to cycle from campus to the stop, 24 minutes on the bus, and a 12-minute walk to school. We can board when we reach the stop. To reach school by 09:40, what is the latest time we can leave campus?", "08:53"),
        ("The boat departs at 00:30 on Monday and takes 45 minutes. The arrival city is 4 hours behind the origin. The next boat departs 25 minutes after arrival. When does the connection depart in destination local time? Give the weekday and HH:MM.", "Sunday 21:40"),
        ("A job requires 30 minutes of assembly followed by 2 hours of cooling. Both steps operate only during factory hours: 08:00 to 15:00 Tuesday to Saturday, pausing when the factory closes. The job starts on Saturday at 14:15. When will cooling end? Give day and HH:MM.","Tuesday 09:45"),
        ("Preparing panels requires 30 minutes. Independent teams can paint doors in 2 hours and fit rails in 40 minutes simultaneously. The rails require 15 minutes to set. How many minutes from beginning panels until both doors are painted and rails set at minimum?", "150"),
    ]);
}

#[test]
fn safety_and_scope() {
    for request in [
        "Between 5 and 100 adults arrived. Making groups of three leaves one over. Forming groups of two leaves one over. How many adults arrived?",
        "Between 10 and 20 adults arrived. Making groups of three leaves three over. Forming groups of two leaves one over. How many adults arrived?",
        "Between 10 and 20 adults arrived. Making groups of three leaves one over. Forming groups of two leaves one over. How many students arrived?",
        "Between 11 and 14 cars arrived. Making groups of three leaves two over. Forming groups of two leaves one over. How many cars arrived?",
        "The watch is correct at 10:00. It loses 60 minutes per hour. When it reads 09:00, what is the real time?",
        "The watch is correct at 24:61. It gains 2 minutes per day. When it reads 23:00, what is the actual time?",
        "A box holds clips and pins in a ratio of 2 to 5. When 1 pins are added and 3 clips removed, the counts are equal. How many items were there initially?",
        "A box holds clips and pins in a ratio of 2 to 5. When 1 clips are added and 5 pins removed, the counts are equal. How many items were there initially? Use HH:MM.",
        "I need a 5 mm layer of sand on a 2 m by 3 m rectangle. Each bucket holds 10 liters. I have 2 liters of stones. How many more buckets must I buy?",
        "A rental costs $2 plus $5 per week under plan X and $6 plus $1 per hour under plan Y. What is the smallest whole number of hours for which X saves at least $1 compared with Y?",
        "A rental costs $2 plus $5 per day under plan X and $6 plus $1 per day under plan Y. What is the smallest whole number of days for which X saves at least $7 compared with Y?",
        "The rectangular field is 5 m by 4 m. A path 3 m wide runs along all four sides inside the field. Paving costs $7 per square meter. How much does paving the path cost?",
    ] {
        assert_eq!(solve(request),None,"{request}");
    }
}

#[test]
fn budget_boundaries_match_the_constructed_document_stack() {
    for sides in ["single-sided", "double-sided"] {
        for pages in [1, 2, 5, 10] {
            for batch in [2, 3, 7] {
                let mut sheets = 0;
                for index in 1..=10 {
                    // One fresh cover, one checklist at the beginning of a
                    // batch, and a new sheet at each physical page break.
                    sheets += 1 + i32::from((index - 1) % batch == 0);
                    for p in 0..pages {
                        if sides == "single-sided" || p % 2 == 0 {
                            sheets += 1;
                        }
                    }
                    for (budget, count) in [(sheets, index), (sheets - 1, index - 1)] {
                        let task=format!("There are {budget} sheets of paper. Each {pages}-page handout is printed {sides} with a separate title sheet. We need a checklist on its own sheet for each set of {batch} handouts including the final partial set. What is the maximum number of handouts we can print?");
                        assert_eq!(solve(&task), Some(count.to_string()), "{task}");
                    }
                }
            }
        }
    }
}

#[test]
fn forbidden_pair_matches_exhaustive_subsets() {
    for a in 2..=5 {
        for b in 2..=5 {
            for k in 2..=a + b {
                for minimum in 1..=2 {
                    let mut count = 0;
                    for mask in 0u32..1 << (a + b) {
                        let first = (mask & ((1 << a) - 1)).count_ones();
                        let second = (mask >> a).count_ones();
                        if first + second == k
                            && first >= minimum
                            && second >= minimum
                            && mask & 3 != 3
                        {
                            count += 1;
                        }
                    }
                    let text=format!("Form a {k}-person panel from {a} dancers and {b} singers. Two named dancers cannot serve together. The panel must have at least {minimum} from each group. How many panels are possible?");
                    assert_eq!(solve(&text), Some(count.to_string()), "{text}");
                }
            }
        }
    }
}

#[test]
fn sales_inversion_binds_roles_even_when_order_changes() {
    for cheap in 0..=8 {
        for premium in 0..=8 {
            let sales = cheap * 4 + premium * 7;
            let lines = [
                format!("Our venue hosted {} visitors", cheap + premium + 3),
                "Three volunteers entered free".to_owned(),
                "Everybody else bought a $7 premium ticket or a $4 economy ticket".to_owned(),
                format!("Ticket receipts were ${sales}"),
            ];
            for first in 0..4 {
                let mut text = String::new();
                for offset in 0..4 {
                    text.push_str(&lines[(first + offset) % 4]);
                    text.push_str(". ");
                }
                for (name, n) in [("economy", cheap), ("premium", premium)] {
                    let task = format!("{text}How many {name} tickets were sold?");
                    assert_eq!(solve(&task), Some(n.to_string()), "{task}");
                }
            }
        }
    }
}

#[test]
fn ambiguous_or_unsupported_bindings_abstain() {
    for text in [
        "A ticket booth has 30 visitors. Everyone bought a $4 green pass or a $4 red pass. Sales were $120. How many green passes were sold?",
        "Two divers sold 5 hats at $10 each. Fuel cost $1 per hat. A broker took 10% of gross sales and a flat rental fee. They kept $30 after all expenses. What was the fuel fee?",
        "A rental costs $2 plus $5 per day under plan X and $6 plus $1 per day under plan Y. What is the least number of days for which Y saves at least $7 compared with X? Give only digits.",
        "Each part is assigned to exactly one of two lines. Alpha handles 30% of parts and rejects 0% of parts it handles. Beta handles 70% of parts and rejects 0% of its parts. What fraction of rejected parts were assigned to Beta?",
        "A box contains apples and pears in a ratio of 4:4. When 2 apples are added and 2 pears are added, the counts are equal. How many items were there initially?",
        "A box contains apples and pears in a ratio of 2:3. When 1 apple is added and 2 pears are removed, the counts are equal. How many items were there initially? Explain.",
        "An event has 10000000000000000000000000000000000 people. Everyone buys a $1 regular ticket or a $2 extra ticket. Sales were $100. How many extra tickets were sold?",
    ] {
        assert!(solve(text).is_none(),"{text}");
    }
}
