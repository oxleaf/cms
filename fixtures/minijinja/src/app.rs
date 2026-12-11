use laravel::Application;
use laravel::foundation::ApplicationBuilder;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        // The library is not named `app`, so the framework is told where to look for config
        // sections, services, commands, listeners, scheduled tasks and seeders.
        .with_config(|config, env| {
            config.discover(env!("CARGO_CRATE_NAME"), env);
        })
        .with_services(|app| {
            app.discover(env!("CARGO_CRATE_NAME"));
        })
        .with_seeders(|seeders, _| {
            seeders.discover(env!("CARGO_CRATE_NAME"));
        })
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_providers(|providers| {
            providers.add(oxleaf::OxleafServiceProvider::new(crate::oxleaf::configure));
            providers.add(fixture_extension::ShopServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.health("/up");
        })
}

pub fn create() -> Application {
    configure().create()
}
