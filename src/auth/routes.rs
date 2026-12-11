//The routes of ra-auth.php, plus team leave and member removal.

use laravel::routing::Router;

use super::{logged, not_logged, team, team_role, user};

pub fn routes(route: &mut Router) {
    //guests only
    route.middleware(not_logged).group(|route| {
        route.post("/auth/user/register", user::register);
        route.post("/auth/user/forgot-password", user::forgot_password);
        route.post("/auth/user/reset-password", user::reset_password);
        route.post("/auth/user/confirm", user::confirm);
        route.post("/auth/user/login", user::login);
    });

    //guests and logged users
    route.post("/auth/user/accept-invite", user::accept_invite);

    //logged
    route.middleware(logged).group(|route| {
        route.get("/auth/user/get", user::get);
        route.post("/auth/user/patch", user::patch);
        route.post("/auth/user/upload-profile-image", user::upload_profile_image);

        route.get("/auth/team", team::list);
        route.post("/auth/team/create", team::create);
        route.post("/auth/team/single/{team_id}", team::single);
        route.post("/auth/team/switch/{team_id}", team::switch);
        route.post("/auth/team/leave/{team_id}", team::leave);
    });

    //owner of the active team
    route.middleware((logged, team_role("owner"))).group(|route| {
        route.get("/auth/team/edit/{team_id}", team::edit);
        route.post("/auth/team/update/{team_id}", team::update);
        route.post("/auth/team/patch/{team_id}", team::patch);
        route.get("/auth/team/delete/{team_id}", team::delete);
        route.post("/auth/team/upload-image/{team_id}", team::upload_image);
        route.post("/auth/team/change-role/{team_id}", team::change_role);
        route.get("/auth/team/list-members/{team_id}", team::list_members);
        route.post("/auth/team/invite/{team_id}", team::invite);
        route.post("/auth/team/resend-invite/{team_id}/{invite_id}", team::resend_invite);
        route.get("/auth/team/delete-invite/{team_id}/{id}", team::delete_invite);
    });

    //owner or admin of the active team
    route.middleware((logged, team_role("owner|admin"))).group(|route| {
        route.get("/auth/team/delete-member/{team_id}/{id}", team::delete_member);
    });
}
