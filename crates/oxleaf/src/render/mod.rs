//! The renderer adapters: [`inertia`] behind the cargo feature `inertia`, and [`minijinja`] behind
//! the cargo feature `minijinja`.
//!
//! A renderer turns the leaf props of a page into the response; the contract is
//! [`Renderer`](crate::delivery::Renderer). An app registers one with `Oxleaf::renderer`.
//!
//! This module also holds what other modules need to know of the adapters without naming them:
//! what the provider registers for them, what `oxleaf:install` writes for each, and what the test
//! kit sets up for them.

#[cfg(feature = "inertia")]
pub mod inertia;
#[cfg(feature = "minijinja")]
pub mod minijinja;

/// The adapters' error renderer and template helpers.
pub(crate) fn register(app: &mut laravel::container::Registrar) {
    #[cfg(feature = "inertia")]
    inertia::register(app);
    #[cfg(feature = "minijinja")]
    minijinja::register_helpers(app.views());
    #[cfg(not(any(feature = "minijinja", feature = "inertia")))]
    let _ = app;
}

/// The variable that switches Inertia's server-side rendering, off for a fixture app's binary that
/// the test kit runs: the fallback of the framework's test configuration.
#[cfg(feature = "testing")]
pub(crate) const SSR_TEST_FALLBACK: (&str, &str) = ("INERTIA_SSR", "false");

/// What `oxleaf:install` writes for each adapter, whatever features the running binary has: the
/// app being installed is not the binary's.
pub(crate) mod scaffold {
    /// An adapter as `oxleaf:install` knows it.
    #[derive(Debug)]
    pub(crate) struct Adapter {
        /// The cargo feature of `oxleaf` that switches it on, and the value of `--renderer`.
        pub(crate) feature: &'static str,
        /// The scaffold of `src/oxleaf.rs` that registers it.
        pub(crate) registration: &'static str,
    }

    /// The adapter whose pages are JavaScript components: Inertia.
    pub(crate) const COMPONENTS: Adapter = Adapter {
        feature: "inertia",
        registration: include_str!("../install/scaffold/oxleaf_inertia.rs"),
    };

    /// The adapter whose pages are templates: minijinja.
    pub(crate) const TEMPLATES: Adapter = Adapter {
        feature: "minijinja",
        registration: include_str!("../install/scaffold/oxleaf_minijinja.rs"),
    };

    /// The values of `--renderer`.
    pub(crate) const FEATURES: [&str; 2] = [COMPONENTS.feature, TEMPLATES.feature];

    /// The message of a run that cannot tell which adapter to register.
    pub(crate) const CHOOSE: &str = "choose a renderer: --renderer inertia or --renderer minijinja";

    /// The next step of a Vue app with the components adapter.
    pub(crate) const NEXT_VUE: &str = "npm install @oxleaf/core @oxleaf/vue   (and register the \
                                       oxleafInertia plugin in resources/js/app.ts)";

    /// The next step of a React app with the components adapter.
    pub(crate) const NEXT_REACT: &str = "npm install @oxleaf/core @oxleaf/react   (and register \
                                         the oxleafInertia plugin in resources/js/app.tsx)";

    /// The next step of an app with the components adapter whose frontend is unknown.
    pub(crate) const NEXT_UNKNOWN: &str = "npm install @oxleaf/core and @oxleaf/vue or \
                                           @oxleaf/react   (and register the oxleafInertia plugin \
                                           in your Inertia entry)";
}

/// What the test kit sets up for the adapters, under names that do not name them.
#[cfg(feature = "testing")]
pub(crate) mod kit {
    /// Whether an app whose renderer has this name runs the adapter's middleware in its `web`
    /// group, as a site's app does.
    pub(crate) fn has_page_middleware(renderer: &str) -> bool {
        #[cfg(feature = "inertia")]
        {
            renderer == super::inertia::NAME
        }
        #[cfg(not(feature = "inertia"))]
        {
            let _ = renderer;
            false
        }
    }

    /// Appends the adapter's middleware to the `web` group.
    pub(crate) fn add_page_middleware(middleware: &mut laravel::http::MiddlewareConfig) {
        #[cfg(feature = "inertia")]
        super::inertia::kit::add_middleware(middleware);
        #[cfg(not(feature = "inertia"))]
        let _ = middleware;
    }

    /// The variable that switches the adapter's server-side rendering on.
    pub(crate) const SSR_ON: (&str, &str) = ("INERTIA_SSR", "true");

    /// The page a fixture's not-found answer renders with a renderer of this name: the template
    /// adapter names its views in lower case, a component adapter its components in Pascal case.
    pub(crate) fn not_found_page(renderer: &str) -> &'static str {
        #[cfg(feature = "minijinja")]
        if renderer == super::minijinja::NAME {
            return "not-found";
        }
        let _ = renderer;
        "NotFound"
    }
}
