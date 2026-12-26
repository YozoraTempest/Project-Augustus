// SPDX-License-Identifier: GPL-3.0-only

//! 列强评分、普通顺位与身份变迁。由调用方汇总同批最终变化后提交。

mod actions;
pub mod break_alliance;
#[cfg(test)]
mod f14_status;
pub mod influence_debt;
mod inputs;
pub mod intervene;
pub use inputs::{GreatPowerHistory, GreatPowersState};
mod membership;
mod score;

pub use membership::{GreatPowers, Membership, MembershipEdge};
pub use score::ScoreBreakdown;

#[cfg(test)]
mod f01_rank {
    use super::{
        GreatPowers,
        Membership::{Grace, Ordinary},
        MembershipEdge::{Gained, Lost},
        ScoreBreakdown,
    };
    use crate::{
        GameDate,
        revolution_types::{
            CountryInstance, CountryStatus, GreatPowerRules, ScoreInput, SubjectDevelopment,
        },
    };
    use std::slice::from_ref;

    fn candidate(tag: &str, development: u64) -> ScoreInput {
        ScoreInput {
            country: CountryInstance {
                tag: tag.into(),
                generation: 1,
            },
            status: CountryStatus::Independent,
            own_development: development,
            subjects: Vec::new(),
            institution_penalty_permille: 0,
        }
    }

    fn leaders() -> Vec<ScoreInput> {
        (1..=7)
            .map(|index| candidate(&format!("A0{index}"), 300))
            .collect()
    }

    #[test]
    fn eighth_seat_breaks_exact_ties_but_preserves_fractional_leads() {
        let mut powers = GreatPowers::default();
        let left = candidate("BBB", 200);
        let mut right = candidate("CCC", 200);
        right.institution_penalty_permille = 250;
        let direct = SubjectDevelopment {
            subject: candidate("DDD", 100).country,
            overlord: right.country.clone(),
            development: 100,
            tributary: false,
        };
        right.subjects = vec![
            direct.clone(),
            direct.clone(),
            SubjectDevelopment {
                subject: candidate("EEE", 100).country,
                tributary: true,
                ..direct.clone()
            },
            SubjectDevelopment {
                subject: candidate("FFF", 100).country,
                overlord: direct.subject.clone(),
                ..direct
            },
        ];
        let mut rows = leaders();
        rows.extend([right.clone(), left.clone()]);
        let today = GameDate::new(1742, 4, 30).unwrap();
        powers.refresh(today, &rows).unwrap();
        let ninth = powers.candidates().nth(8).unwrap();
        assert_eq!(ninth.country, right.country);
        assert_eq!((ninth.numerator(), ninth.denominator()), (250_000, 1_250));
        assert_eq!(powers.membership(&left.country), Some(Ordinary { rank: 8 }));
        assert_eq!(powers.membership(&right.country), None);

        right.subjects.remove(1);
        right.subjects[0].development = 101;
        powers.refresh(today, from_ref(&right)).unwrap();
        let eighth = powers.candidates().nth(7).unwrap();
        assert_eq!(eighth.rounded_score(), 200);
        assert_eq!(
            powers.membership(&right.country),
            Some(Ordinary { rank: 8 })
        );
        let mut successor = right.clone();
        successor.country.generation += 1;
        successor.subjects[0].overlord = successor.country.clone();
        let tied = ScoreBreakdown::calculate(&successor, &GreatPowerRules::default())
            .unwrap()
            .unwrap();
        assert!(eighth.rank_cmp(&tied).is_lt());

        // 相邻大数在低精度浮点下相同，分母也超过 u32 的上界。
        let mut large = candidate("BBB", u64::MAX - 1);
        large.institution_penalty_permille = u32::MAX;
        let mut larger = large.clone();
        larger.country.tag = "CCC".into();
        larger.own_development += 1;
        powers.refresh(today, &[large, larger]).unwrap();
        assert_eq!(powers.candidates().next().unwrap().country, right.country);
    }

    #[test]
    fn grace_keeps_identity_without_a_seat_and_return_wins_on_expiry() {
        let mut powers = GreatPowers::default();
        let mut rows = leaders();
        let mut incumbent = candidate("BBB", 200);
        rows.push(incumbent.clone());
        let fell_on = GameDate::new(1742, 12, 31).unwrap();
        let expires_on = GameDate::new(1747, 12, 31).unwrap();
        powers
            .refresh(fell_on.previous_day().unwrap(), &rows)
            .unwrap();
        let challenger = candidate("CCC", 201);
        let gained = powers.refresh(fell_on, from_ref(&challenger)).unwrap();
        assert_eq!(gained, [Gained(challenger.country.clone())]);
        assert_eq!(
            powers.membership(&challenger.country),
            Some(Ordinary { rank: 8 })
        );
        let grace = Some(Grace {
            fell_on,
            expires_on,
        });
        assert_eq!(powers.membership(&incumbent.country), grace);
        incumbent.own_development = 199;
        assert!(
            powers
                .refresh(expires_on.previous_day().unwrap(), from_ref(&incumbent))
                .unwrap()
                .is_empty()
        );
        assert_eq!(powers.membership(&incumbent.country), grace);
        let mut absent = powers.clone();
        assert_eq!(
            absent.refresh(expires_on, &[]).unwrap(),
            [Lost(incumbent.country.clone())]
        );
        assert_eq!(absent.membership(&incumbent.country), None);
        assert!(absent.refresh(expires_on, &[]).unwrap().is_empty());

        incumbent.own_development = 350;
        assert!(
            powers
                .refresh(expires_on, from_ref(&incumbent))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            powers.membership(&incumbent.country),
            Some(Ordinary { rank: 1 })
        );
        assert_eq!(
            powers.next_expiry(),
            Some(GameDate::new(1752, 12, 31).unwrap())
        );
        incumbent.own_development = 250;
        assert!(
            powers
                .refresh(expires_on, from_ref(&incumbent))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            powers.membership(&incumbent.country),
            Some(Ordinary { rank: 8 })
        );
    }

    #[test]
    fn loss_of_eligibility_removes_grace_and_isolates_reused_tags() {
        let mut powers = GreatPowers::new(GreatPowerRules {
            seats: 2,
            ..Default::default()
        });
        let today = GameDate::new(1742, 2, 28).unwrap();
        let mut subject = candidate("AAA", 100);
        let mut annexed = candidate("BBB", 200);
        let mut reused = candidate("C01", 300);
        reused.status = CountryStatus::Tributary;
        powers
            .refresh(today, &[subject.clone(), annexed.clone()])
            .unwrap();
        assert_eq!(
            powers.refresh(today, from_ref(&reused)).unwrap(),
            [Gained(reused.country.clone())]
        );
        assert!(matches!(
            powers.membership(&subject.country),
            Some(Grace { .. })
        ));

        let old = reused.country.clone();
        reused.country.generation += 1;
        subject.status = CountryStatus::Subject;
        annexed.status = CountryStatus::Extinct;
        let edges = powers
            .refresh(today, &[reused.clone(), annexed.clone(), subject.clone()])
            .unwrap();
        assert_eq!(
            edges,
            [
                Lost(subject.country),
                Lost(annexed.country),
                Lost(old.clone()),
                Gained(reused.country.clone())
            ]
        );
        assert_eq!(powers.membership(&old), None);
        assert_eq!(
            powers.membership(&reused.country),
            Some(Ordinary { rank: 1 })
        );
        assert_eq!(powers.next_expiry(), None);
        assert_eq!(powers.candidates().count(), 1);
    }
}
