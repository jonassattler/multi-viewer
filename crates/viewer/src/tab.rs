//! The tabs in the window's header: what its middle shows.

use egui::Color32;

use crate::carbon::{header, Icon};
use crate::tr;

/// What the middle of the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// The plots, over one time.
    #[default]
    TimeSeries,
    /// The plots under a map of where they were recorded.
    Geospatial,
    /// What scripts made of the series over an x of its own, on pages that are divided freely.
    Analysis,
    /// Tables of the KPIs that scripts make, on such pages too.
    Kpi,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::TimeSeries, Tab::Geospatial, Tab::Analysis, Tab::Kpi];

    pub fn label(self) -> &'static str {
        match self {
            Tab::TimeSeries => tr!("chrome-tab-time-series"),
            Tab::Geospatial => tr!("chrome-tab-map"),
            Tab::Analysis => tr!("chrome-tab-analysis"),
            Tab::Kpi => tr!("chrome-tab-kpis"),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tab::TimeSeries => tr!("chrome-tab-time-series.hint"),
            Tab::Geospatial => tr!("chrome-tab-map.hint"),
            Tab::Analysis => tr!("chrome-tab-analysis.hint"),
            Tab::Kpi => tr!("chrome-tab-kpis.hint"),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Tab::TimeSeries => Icon::ChartLine,
            Tab::Geospatial => Icon::Map,
            Tab::Analysis => Icon::ChartHistogram,
            Tab::Kpi => Icon::Meter,
        }
    }

    /// Its icon's colour, on the header, which is dark in either theme.
    pub fn colour(self) -> Color32 {
        match self {
            Tab::TimeSeries => header::TIME_SERIES,
            Tab::Geospatial => header::GEOSPATIAL,
            Tab::Analysis => header::ANALYSIS,
            Tab::Kpi => header::KPI,
        }
    }

    /// Whether the plots are shown that stand over one time.
    pub fn has_plots(self) -> bool {
        matches!(self, Tab::TimeSeries | Tab::Geospatial)
    }
}
