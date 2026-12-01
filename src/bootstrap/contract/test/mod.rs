mod enrollment;
mod eval;
mod nix;
mod question;

use serde_json::json;

use super::{Answers, Input, RepoPath, wire};
use crate::bootstrap::{Recipient, SshKey, remote::test::nixos};

const NOVA: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBqyOKVkbPDCemEVQJa2aQiocqctG5AenH2AeYZEHd/L";
/// made with `age-keygen -pq | age-keygen -y`
const NOVA_RECIPIENT: &str = "age1pq1cyq63jeztj6lsa6cvayw9af7e6azkvecr0vqvvcx89lsfvnn9ug2pw6yfwf7grepmrz0s4smpxyvchvudkqa30dlxdarpvgh02ye4c3ugpp2ypt7wfvp4kd6e34ya2tezxn0zjefcv0guy4kmpem5jnfp4y23sjfar9tvk2l406ulxlmhwzs9ts8zj78mmqgycar0qqh0y003y4ewzpphcm5s24upqjxetnfc9nsjdx9eu2nhr5t5p9sf28fet5fpwt4l4pj4s3848qepcv4vj0p7g049s3d7c6m2n2evu58sw29kpts62s7dwktdphuvpwfhdvp79w6gfdkv3gql9drnpltgdsczqgc5y9nxwux9a9pq25edsgt3263mvpaxndrmw45vawr0spxyuk3qsy6lc7guye4xxruttfjq29srgnzfs65l0meck7nk9lnskdxrpjgwfnmrre9fmn88n9eqw0jkxfl4eyuwf0r03g3rp342vw47yz9mgjyn4ttgqrg3jwssjymzq2d68sq74ctjyspyek83s7ehc9pfj3ztfn3gr8jfwf26satjx9dkj94cq4ugxq2jzqc75pnelrzvaenljs5j3jl9ju5mgdh9wy2v9gsk4vnczjnpgzfxcf882s8vkm26lyxdxfz9dyfnjdqvuv7n5nm376uss4kxyk0ljer3ds8tgdhujkuh4mgyhkrx66kkjcdpcmqu5h5vd8qvn28g39yfk3ne6j8dmc34emknsh32ddj4vuy9ccf8neg97x9xvxzhs7krtyggcc4sh4e995my2tk3qza2p2gas6r0kl2q9rqsa3wafhdr0rx6wtt0q7r8v3ndgk4vapuu894fykpmcdtdsn0gztlc6xerczg88s35lh4y3dvfzvd4gc6qgglekuen9a4d4xhqhx6fwl2ra4vcmdrmdc232ddcwd8gadnp767qlmqesjcywyd2ts4xamxpekydyayjyapt26pfpu9xtx9kavgr0gvyewkkw57gcnr6pne8k4ee4kpmgjvx8rf3gvsepg0rcrezljsd34nh39cj65g8w9jwf2sf0evqvkkqus24yd5xf47yetfr3p8f2k4tdx6c3m0jadv3vqwd62r2f2gz529pfkj24j2t640zce2qaxgwklhxhlt9d67jeqla06gwwzkgahvnysff2avmvzycva6dwtnk4gfsx79lqk8yprckxnuhc2k04c60yk3pvs97qncxsf8hu4ywj7gxduefzv0hxaqv8sxpla8gm2vrzwlgdunwxc6zjc5gndktml3fdc55rzv4rq34gr3me8yfsf2cm20f2rxd3tt4kp23jm9dkufzuaa2kqszdrwv7qp5pszztsfztdtd2acg2p2ptfm70xeypymhytcmspch6tflds3d8m53rt3wg7n9q4agaresturjkqysjwj0226h3dq6zdv0zc69sp45xcdq4rlz2fcwk9q8acrz943yq6xvykeyuyedv4pgcqnv8nz94y8sm65kw5pf3e6rpvklwn2jmytzemj2g2xc6gsljmjhw9fsxau58qany27hz6etcvxwq8udmz7zpuq0dk53puehnt2m5x6ygkh9g3ldqckmeyc2k6hfy2ewmz9gn4fxcqaau9y5gcedh5t96vzzsm4u3fcdqgchyu8x5fxe5xqhv8057wvyygykpek9xwmth7wryel0jm32qqf7c98gqfyhchvs70tcvjsfewg8vjhxqcvpfazxtn9zer72peq7hkzywxhyjsyfvygjjds9crqc7jtuqjgck8a0djhvs0a5x483s2u8t69ytcekqm6hw509acu4xd3stukkmggtrscd78addktj3rr0yh24yjequlh289yvkxfrqxjykyygscr0snjn9z0zxmx0spw945hxghm6hx4wx9nqnzvxg8a33k4";

#[test]
fn the_input_is_name_host_key_recipient_facts_and_answers() {
    let mut answers = Answers::default();
    answers.insert("type".into(), "server".into());
    let input = Input {
        name: "nova".parse().unwrap(),
        host_key: SshKey::parse(NOVA).unwrap(),
        recipient: Recipient::parse(NOVA_RECIPIENT).unwrap(),
        facts: nixos(),
        answers,
    };

    let value = serde_json::to_value(&input).unwrap();
    let keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["answers", "facts", "hostKey", "name", "recipient"]);
    assert_eq!(value["name"], "nova");
    assert_eq!(value["hostKey"], NOVA);
    assert_eq!(value["recipient"], NOVA_RECIPIENT);
    assert_eq!(value["answers"], json!({ "type": "server" }));
    assert_eq!(value["facts"]["osVersion"], "26.05");
}

#[test]
fn questions_of_each_kind_parse() {
    let questions: Vec<wire::Question> = serde_json::from_value(json!([
        {
            "id": "type", "prompt": "what kind of machine is it?", "kind": "choice",
            "choices": [
                { "value": "server", "label": "server", "help": "always on" },
                { "value": "desktop", "label": "desktop" },
            ],
            "default": "server",
        },
        { "id": "admin", "prompt": "an admin?", "kind": "confirm", "default": false },
        { "id": "zone", "prompt": "time zone", "kind": "text", "default": null, "pattern": "[A-Za-z_/]+" },
    ]))
    .unwrap();

    assert_eq!(questions[0].kind, wire::QuestionKind::Choice);
    assert_eq!(questions[0].choices.as_ref().unwrap()[1].help, None);
    assert_eq!(
        questions[0].default,
        Some(wire::Default::Text("server".into()))
    );
    assert_eq!(questions[1].default, Some(wire::Default::Bool(false)));
    assert_eq!(questions[2].default, None);
    assert_eq!(questions[2].pattern.as_deref(), Some("[A-Za-z_/]+"));
}

#[test]
fn a_question_the_schema_does_not_describe_is_refused() {
    for bad in [
        json!({ "id": "a", "prompt": "p", "kind": "text", "hint": "?" }),
        json!({ "id": "a", "prompt": "p", "kind": "number" }),
        json!({ "id": "a", "kind": "text" }),
        json!({ "id": "a", "prompt": "p", "kind": "choice", "choices": [{ "value": "x" }] }),
    ] {
        assert!(
            serde_json::from_value::<wire::Question>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

pub(super) fn enrollment() -> serde_json::Value {
    json!({
        "files": { "hosts/nova/flake.nix": "{ }\n", "hosts/nova/host.pub": format!("{NOVA}\n") },
        "secrets": {
            "hosts/nova/password.age": { "kind": "password", "prompt": "root's password" },
            "modules/common/ssh/main/nova.age": { "kind": "ssh-ed25519", "comment": "r3dlust@nova" },
            "hosts/nova/token.age": { "kind": "random" },
            "hosts/nova/api.age": { "kind": "text", "prompt": "paste the token", "comment": null, "bytes": 16 },
        },
        "firstSwitch": { "installBootloader": true },
        "messages": {
            "enroll": "feat(nova): join the fleet",
            "rekey": "chore(nova): rekey secrets",
            "title": "feat(nova): join the fleet",
            "body": "adds nova",
        },
        "notes": ["sign nova in to Tailscale"],
    })
}

#[test]
fn an_enrollment_parses_with_its_defaults() {
    let enrollment: wire::Enrollment = serde_json::from_value(enrollment()).unwrap();

    assert_eq!(enrollment.files.len(), 2);
    assert!(enrollment.first_switch.install_bootloader);
    assert_eq!(enrollment.messages.rekey, "chore(nova): rekey secrets");
    assert_eq!(enrollment.notes, ["sign nova in to Tailscale"]);

    let token = &enrollment.secrets["hosts/nova/token.age"];
    assert_eq!(token.kind, wire::SecretKind::Random);
    assert_eq!(token.bytes, 32);
    assert_eq!(enrollment.secrets["hosts/nova/api.age"].bytes, 16);
    assert_eq!(
        enrollment.secrets["modules/common/ssh/main/nova.age"].kind,
        wire::SecretKind::SshEd25519
    );
}

#[test]
fn an_enrollment_missing_a_part_or_with_an_extra_one_is_refused() {
    for field in ["files", "secrets", "firstSwitch", "messages", "notes"] {
        let mut value = enrollment();
        value.as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<wire::Enrollment>(value).is_err(),
            "{field}"
        );
    }

    let mut extra = enrollment();
    extra["firstSwitch"]["action"] = json!("boot");
    assert!(serde_json::from_value::<wire::Enrollment>(extra).is_err());

    let mut kind = enrollment();
    kind["secrets"]["hosts/nova/token.age"]["kind"] = json!("command");
    assert!(serde_json::from_value::<wire::Enrollment>(kind).is_err());
}

#[test]
fn the_head_and_the_recipients_parse() {
    let head: wire::Head =
        serde_json::from_value(json!({ "version": 2, "identity": "/etc/age/host_key" })).unwrap();
    assert_eq!(head.version, 2);

    let recipients: wire::Recipients = serde_json::from_value(json!({
        "hosts/nova/password.age": [NOVA_RECIPIENT],
        "hosts/oracle-1/niks3/api-token.age": null,
    }))
    .unwrap();
    assert_eq!(recipients["hosts/oracle-1/niks3/api-token.age"], None);
}

#[test]
fn repository_paths_stay_inside_the_repository() {
    for good in [
        "hosts/nova/flake.nix",
        "a.age",
        ".coeus/bootstrap.nix",
        "x/.gitignore",
    ] {
        assert_eq!(good.parse::<RepoPath>().unwrap().as_str(), good);
    }
    for bad in [
        "",
        "/etc/passwd",
        "../x",
        "hosts/../../x",
        "hosts//nova",
        "./hosts",
        "hosts/nova/",
        ".git/config",
        "x/.git/hooks",
        "a\\b",
    ] {
        assert!(bad.parse::<RepoPath>().is_err(), "{bad:?}");
    }
    assert!(
        "hosts/nova/password.age"
            .parse::<RepoPath>()
            .unwrap()
            .is_secret()
    );
}

#[test]
fn the_input_reaches_nix_as_a_string_nothing_interpolates() {
    assert_eq!(super::nix_string("plain"), r#""plain""#);
    assert_eq!(
        super::nix_string(r#"a "quote", a \ and ${x}"#),
        r#""a \"quote\", a \\ and \${x}""#
    );
    // a `$` not before `{` is plain text, and nix keeps a newline as it is
    assert_eq!(super::nix_string("$5 $ \n"), "\"$5 $ \n\"");
    assert_eq!(super::nix_string("$${x}"), r#""$\${x}""#);
}
