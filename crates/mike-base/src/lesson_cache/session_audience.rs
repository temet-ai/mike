use super::run_rules::DeliveryStep;
use super::snapshot::{InjectableLesson, LessonAudience};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionAudience {
    Operator,
    Unattended,
    FleetSeat { ruled: Vec<DeliveryStep> },
    Stage { key: String, attended: bool },
}

impl SessionAudience {
    pub fn admits(&self, lesson: &InjectableLesson) -> bool {
        if let Some(LessonAudience::StageRole(role)) = &lesson.audience {
            return matches!(self, Self::Stage { key, .. } if key == role);
        }
        let for_any = lesson.audience == Some(LessonAudience::Any);
        match self {
            Self::Operator | Self::Stage { attended: true, .. } => true,
            Self::Unattended | Self::Stage { .. } => for_any,
            Self::FleetSeat { ruled } => {
                for_any && !ruled.iter().any(|step| step.is_named_in(&lesson.text))
            }
        }
    }

    pub fn admits_topic(&self, topic: &str) -> bool {
        match self {
            Self::FleetSeat { ruled } => {
                let name = topic.replace(['-', '_', ':'], " ");
                !ruled.iter().any(|step| step.is_named_in(&name))
            }
            Self::Operator | Self::Unattended | Self::Stage { .. } => true,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Unattended => "unattended",
            Self::FleetSeat { .. } => "fleet_seat",
            Self::Stage { .. } => "stage",
        }
    }
}
