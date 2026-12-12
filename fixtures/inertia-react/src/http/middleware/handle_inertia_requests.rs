use laravel::inertia;

/// The app's Inertia setup: the framework's defaults, with the root view `resources/views/app.html`.
pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {}
