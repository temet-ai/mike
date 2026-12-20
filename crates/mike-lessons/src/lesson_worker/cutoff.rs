use chrono::{DateTime, Days, NaiveDate, TimeZone, Utc};

const LAST_HOUR: u8 = 23;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NightlyHour {
    pub last: DateTime<Utc>,
    pub next: DateTime<Utc>,
}

impl NightlyHour {
    pub fn around<Tz: TimeZone>(now: &DateTime<Tz>, hour: u8) -> Option<Self> {
        let today = now.date_naive();
        let hour = u32::from(hour.min(LAST_HOUR));
        let passes: Vec<DateTime<Utc>> = [
            today.checked_sub_days(Days::new(1)),
            Some(today),
            today.checked_add_days(Days::new(1)),
        ]
        .into_iter()
        .flatten()
        .filter_map(|day| instant_on(&now.timezone(), day, hour))
        .collect();
        let now = now.to_utc();
        let last = passes.iter().copied().rfind(|pass| *pass <= now)?;
        let next = passes.iter().copied().find(|pass| *pass > now)?;
        Some(Self { last, next })
    }
}

fn instant_on<Tz: TimeZone>(zone: &Tz, day: NaiveDate, hour: u32) -> Option<DateTime<Utc>> {
    (hour..=u32::from(LAST_HOUR))
        .filter_map(|hour| day.and_hms_opt(hour, 0, 0))
        .find_map(|local| zone.from_local_datetime(&local).earliest())
        .map(|at| at.to_utc())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, FixedOffset};

    fn local(day: u32, hour: u32, minute: u32) -> Option<DateTime<FixedOffset>> {
        FixedOffset::east_opt(2 * 3_600)?
            .with_ymd_and_hms(2026, 12, day, hour, minute, 0)
            .single()
    }

    #[test]
    fn nightly_hour_around_its_boundary_moves_by_one_day() -> anyhow::Result<()> {
        let missing = || anyhow::anyhow!("no such local time");
        let seventeenth = local(17, 3, 0).ok_or_else(missing)?.to_utc();
        for (now, last) in [
            (local(17, 2, 59), seventeenth - Duration::days(1)),
            (local(17, 3, 0), seventeenth),
            (local(17, 23, 59), seventeenth),
            (local(18, 2, 59), seventeenth),
            (local(18, 3, 1), seventeenth + Duration::days(1)),
        ] {
            let now = now.ok_or_else(missing)?;
            let around = NightlyHour::around(&now, 3);
            assert_eq!(
                around,
                Some(NightlyHour {
                    last,
                    next: last + Duration::days(1)
                }),
                "{now}"
            );
        }
        Ok(())
    }

    #[test]
    fn nightly_hour_at_midnight_and_past_the_clock_stays_inside_the_day() -> anyhow::Result<()> {
        let now = local(17, 23, 30).ok_or_else(|| anyhow::anyhow!("no such local time"))?;
        let midnight = NightlyHour::around(&now, 0).map(|hour| hour.last);
        assert_eq!(midnight, local(17, 0, 0).map(|at| at.to_utc()));
        let clamped = NightlyHour::around(&now, 24).map(|hour| hour.last);
        assert_eq!(clamped, local(17, 23, 0).map(|at| at.to_utc()));
        Ok(())
    }
}
