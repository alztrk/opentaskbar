// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(clippy::assigning_clones, clippy::map_unwrap_or)]
use crate::ui::settings::*;

pub(crate) fn weather_picker_selection(settings: &DockSettings) -> (String, Vec<String>, usize) {
    let city_label = settings.weather_city.trim();
    if city_label.is_empty() {
        return (String::new(), Vec::new(), usize::MAX);
    }
    let country = weather_country_for(city_label);
    let city = city_label
        .rsplit_once(", ")
        .map_or(city_label, |(city, _)| city);
    let mut cities = city_list(&country);
    let index = select_weather_city(&mut cities, city);
    (country, cities, index)
}

fn select_weather_city(cities: &mut Vec<String>, city: &str) -> usize {
    if let Some(index) = cities.iter().position(|c| c.eq_ignore_ascii_case(city)) {
        index
    } else {
        let index = cities.len();
        cities.push(city.to_owned());
        index
    }
}

impl SettingsView {
    pub(crate) fn sync_weather_picker(&mut self, cx: &mut Context<Self>) {
        (
            self.weather_country,
            self.weather_cities,
            self.weather_city_index,
        ) = weather_picker_selection(&self.settings);
        self.weather_reload_generation = self.weather_reload_generation.wrapping_add(1);
        self.weather_auto_applied = false;
        if matches!(
            self.open_dropdown.as_deref(),
            Some("weather-country" | "weather-city")
        ) {
            self.open_dropdown = None;
        }
        self.country_picker.clear();
        self.city_picker.clear();
        self.refresh_weather_cities(cx);
    }

    /// Persists `"City, Country"` as soon as a picker selection changes.
    pub(crate) fn apply_weather_location(&mut self, cx: &mut Context<Self>) {
        let Some(city) = self.weather_cities.get(self.weather_city_index).cloned() else {
            return;
        };
        self.settings.weather_city = if self.weather_country.is_empty() {
            city
        } else {
            format!("{city}, {}", self.weather_country)
        };
        self.auto_save(cx);
    }

    /// Fills an empty saved location from Windows geolocation. The probe runs off the UI thread;
    /// if the user types a city before it finishes, the result is discarded.
    pub(crate) fn auto_detect_location(&mut self, cx: &mut Context<Self>) {
        let generation = self.weather_reload_generation;
        cx.spawn(async move |this, cx| {
            let detected = cx
                .background_executor()
                .spawn(async { country_city::geolocate() })
                .await;
            let summary = detected
                .as_ref()
                .map(|(country, city)| format!("{city}, {country}"))
                .unwrap_or_else(|| "denied or unavailable".to_owned());
            let _ = this.update(cx, |view, cx| {
                if view.weather_reload_generation != generation {
                    return;
                }
                if let Some(value) =
                    location_auto_fill_value(&view.settings.weather_city, &detected)
                {
                    view.settings.weather_city = value.clone();
                    view.sync_weather_picker(cx);
                    view.weather_auto_applied = true;
                    view.auto_save(cx);
                    opentaskbar_core::log::info(format!(
                        "Automatic weather location applied: {value}"
                    ));
                } else {
                    opentaskbar_core::log::info(format!(
                        "Automatic weather location skipped (saved city or permission): {summary}"
                    ));
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl SettingsView {
    /// Loads the full country list from `country_city::fetch_countries` off the UI thread.
    /// The complete offline ISO catalogue is shown immediately; the API list replaces it.
    pub(crate) fn refresh_weather_countries(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let countries = cx
                .background_executor()
                .spawn(async { country_city::fetch_countries() })
                .await;
            let _ = this.update(cx, |_, cx| {
                if !countries.is_empty() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Refreshes the city list from `country_city::fetch_cities` off the UI thread.
    /// The offline catalogue is shown immediately; the live list replaces it on arrival.
    pub(crate) fn refresh_weather_cities(&mut self, cx: &mut Context<Self>) {
        let country = self.weather_country.clone();
        if country.is_empty() {
            return;
        }
        let generation = self.weather_reload_generation;
        cx.spawn(async move |this, cx| {
            let requested_country = country.clone();
            let fetched = cx
                .background_executor()
                .spawn(async move { country_city::fetch_cities(&requested_country) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if !fetched.is_empty()
                    && view.weather_country.eq_ignore_ascii_case(&country)
                    && view.weather_reload_generation == generation
                {
                    let selected = view.weather_cities.get(view.weather_city_index).cloned();
                    view.weather_cities = fetched;
                    view.weather_city_index = selected.as_deref().map_or(usize::MAX, |name| {
                        select_weather_city(&mut view.weather_cities, name)
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn render_weather_picker(
        &self,
        t: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let cities = &self.weather_cities;
        let mut label = cities.get(self.weather_city_index).map_or_else(
            || loc::t("WeatherCityHint"),
            |city| {
                if self.weather_country.is_empty() {
                    city.clone()
                } else {
                    format!("{city}, {}", self.weather_country)
                }
            },
        );
        if self.weather_auto_applied {
            label.push_str(" · ");
            label.push_str(&loc::t("WeatherLocationUsed"));
        }

        let country_opts: Vec<DropdownOption> = country_city::countries()
            .into_iter()
            .map(|(code, name)| {
                let entity = cx.entity().downgrade();
                let flag_name = name.clone();
                let country_name = name.clone();
                DropdownOption {
                    label: SharedString::from(name),
                    flag_path: country_flag_path(&flag_name).or_else(|| country_flag_path(&code)),
                    glyph: None,
                    selected: self.weather_country.eq_ignore_ascii_case(&country_name),
                    on_select: std::rc::Rc::new(move |_win, app| {
                        let _ = entity.update(app, |this, cx| {
                            this.open_dropdown = None;
                            this.weather_country = country_name.clone();
                            this.weather_cities = city_list(&this.weather_country);
                            this.weather_city_index = usize::MAX;
                            this.weather_auto_applied = false;
                            this.refresh_weather_cities(cx);
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();

        let city_opts: Vec<DropdownOption> = cities
            .iter()
            .enumerate()
            .map(|(idx, c)| {
                let entity = cx.entity().downgrade();
                DropdownOption {
                    label: SharedString::from(c.clone()),
                    flag_path: None,
                    glyph: None,
                    selected: self.weather_city_index == idx,
                    on_select: std::rc::Rc::new(move |_win, app| {
                        let _ = entity.update(app, |this, cx| {
                            this.open_dropdown = None;
                            this.weather_city_index = idx;
                            this.weather_auto_applied = false;
                            this.apply_weather_location(cx);
                            cx.notify();
                        });
                    }),
                }
            })
            .collect();

        let unit_opts: Vec<DropdownOption> = [
            (TemperatureUnit::Celsius, "°C"),
            (TemperatureUnit::Fahrenheit, "°F"),
        ]
        .into_iter()
        .map(|(unit, lbl)| {
            let entity = cx.entity().downgrade();
            DropdownOption {
                label: SharedString::from(lbl),
                flag_path: None,
                glyph: None,
                selected: self.settings.weather_unit == unit,
                on_select: std::rc::Rc::new(move |_win, app| {
                    let _ = entity.update(app, |this, cx| {
                        this.open_dropdown = None;
                        this.settings.weather_unit = unit;
                        this.auto_save(cx);
                    });
                }),
            }
        })
        .collect();

        vec![
            setting_row_desc(
                t,
                Some("\u{E774}"),
                loc::t("WeatherCountry"),
                loc::t("SettingDescWeatherCountry"),
                self.make_searchable_dropdown(
                    "weather-country",
                    t,
                    &self.country_picker_focus,
                    &country_opts,
                    cx,
                ),
            )
            .into_any_element(),
            setting_row_desc(
                t,
                Some("\u{E707}"),
                loc::t("WeatherCityProvince"),
                loc::t("SettingDescWeatherCity"),
                self.make_searchable_dropdown(
                    "weather-city",
                    t,
                    &self.city_picker_focus,
                    &city_opts,
                    cx,
                ),
            )
            .into_any_element(),
            setting_row_desc(
                t,
                Some("\u{E896}"),
                loc::t("WeatherRefreshCities"),
                loc::t("SettingDescWeatherRefreshCities"),
                button(
                    "btn-weather-fetch-cities",
                    t,
                    loc::t("WeatherFetchFromApi"),
                    ButtonVariant::Secondary,
                    cx.listener(|this, _, _, cx| {
                        this.refresh_weather_countries(cx);
                        this.refresh_weather_cities(cx);
                    }),
                ),
            )
            .into_any_element(),
            self.target_row(
                "WeatherUnit",
                t,
                Some("\u{E9CA}"),
                loc::t("WeatherUnit"),
                self.make_dropdown("weather-unit", t, unit_opts, cx),
            ),
            setting_row_desc(
                t,
                Some("\u{E81D}"),
                loc::t("WeatherLocation"),
                label,
                button(
                    "btn-weather-apply",
                    t,
                    loc::t("Apply"),
                    ButtonVariant::Primary,
                    cx.listener(|this, _, _, cx| {
                        this.weather_auto_applied = false;
                        this.apply_weather_location(cx);
                    }),
                ),
            )
            .into_any_element(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_selection_follows_imported_city_and_reset() {
        let mut settings = DockSettings {
            weather_city: "Hanoi, Vietnam".to_owned(),
            ..DockSettings::default()
        };
        let (country, cities, index) = weather_picker_selection(&settings);
        assert_eq!(country, "Vietnam");
        assert!(cities[index].eq_ignore_ascii_case("Hanoi"));

        settings.weather_city = "Small Town, Canada".to_owned();
        let (country, cities, index) = weather_picker_selection(&settings);
        assert_eq!(country, "Canada");
        assert_eq!(cities[index], "Small Town");

        let (country, cities, index) = weather_picker_selection(&DockSettings::default());
        assert_eq!(country, "");
        assert_eq!(cities, [] as [String; 0]);
        assert_eq!(index, usize::MAX);
    }
}
