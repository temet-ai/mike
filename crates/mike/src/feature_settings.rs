pub fn install() {
    crate::parts::register(crate::parts::all());
    crate::launch_settings::register();
    crate::channel_link_settings::register();
    crate::knowledge_settings::register();
    crate::features_settings::register();
    crate::lessons_settings::register();
}
