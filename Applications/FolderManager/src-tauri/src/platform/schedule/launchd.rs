// Label and property list of the launchd agent of one scheduled task.
use super::{Every, Job};

pub(super) fn label(id: &str) -> String {
    format!("com.mikeworldyt.{id}")
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(super) fn plist(job: &Job) -> String {
    let day = match job.every {
        Every::Day => "",
        Every::Week => "<key>Weekday</key><integer>1</integer>",
        Every::Month => "<key>Day</key><integer>1</integer>",
    };
    let (label, exe, flag, root) = (xml(&label(job.id)), xml(job.exe), xml(job.flag), xml(job.root));
    let (hour, minute) = (job.hour, job.minute);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{label}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe}</string>
    <string>{flag}</string>
    <string>{root}</string>
  </array>
  <key>StartCalendarInterval</key>
  <dict><key>Hour</key><integer>{hour}</integer><key>Minute</key><integer>{minute}</integer>{day}</dict>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn job(schedule: &str) -> Job<'static> {
        Job::new("id-1", Path::new("/Applications/My App/fm"), "--sync", Path::new(r#"/Users/ana/A & <B> "50%""#), schedule, "12:30").unwrap()
    }

    #[test]
    fn each_argument_is_its_own_escaped_string() {
        let text = plist(&job("DAILY"));
        assert!(text.contains("<key>Label</key><string>com.mikeworldyt.id-1</string>"), "{text}");
        assert!(text.contains("<string>/Applications/My App/fm</string>\n    <string>--sync</string>"), "{text}");
        assert!(text.contains(r#"<string>/Users/ana/A &amp; &lt;B&gt; "50%"</string>"#), "{text}");
    }

    #[test]
    fn the_calendar_follows_the_frequency() {
        let time = "<key>Hour</key><integer>12</integer><key>Minute</key><integer>30</integer>";
        assert!(plist(&job("DAILY")).contains(&format!("<dict>{time}</dict>")));
        assert!(plist(&job("WEEKLY")).contains(&format!("{time}<key>Weekday</key><integer>1</integer>")));
        assert!(plist(&job("MONTHLY")).contains(&format!("{time}<key>Day</key><integer>1</integer>")));
    }
}
