//! What kind of device this is. The server's page draws it.
//! Asks in the same order as systemd's `hostnamectl chassis`, which not every system has: a virtual machine first, then what the maker says.

/// Android also runs on tablets, but those do the same.
#[cfg(target_os = "android")]
pub fn kind() -> &'static str {
	"phone"
}

#[cfg(not(target_os = "android"))]
pub fn kind() -> &'static str {
	use std::fs::read_to_string;

	let is_virtual = read_to_string("/proc/cpuinfo").is_ok_and(|text| is_virtual(&text));
	if is_virtual { "server" } else { kind_of(read_to_string("/sys/class/dmi/id/chassis_type").unwrap_or_default().trim()) }
}

/// Some virtual machines say that they are a desktop, so this comes first.
#[cfg(any(test, not(target_os = "android")))]
fn is_virtual(cpuinfo: &str) -> bool {
	cpuinfo.lines().find(|line| line.starts_with("flags")).is_some_and(|flags| flags.split_whitespace().any(|flag| flag == "hypervisor"))
}

/// The maker's number for the shape of the computer, from the SMBIOS standard. Laptops and desktops have one, so what has none is most likely a server somewhere.
#[cfg(any(test, not(target_os = "android")))]
fn kind_of(chassis: &str) -> &'static str {
	match chassis {
		"8" | "9" | "10" | "14" | "30" | "31" | "32" => "laptop",
		"3" | "4" | "5" | "6" | "7" | "13" | "15" | "16" | "24" | "35" | "36" => "desktop",
		_ => "server",
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn tells_laptops_and_desktops_from_servers() {
		assert_eq!(["10", "31", "3", "35", "1", "17", "23", ""].map(kind_of), ["laptop", "laptop", "desktop", "desktop", "server", "server", "server", "server"]);
		assert!(is_virtual("processor\t: 0\nflags\t\t: fpu hypervisor lahf_lm\n"));
		assert!(!is_virtual("processor\t: 0\nflags\t\t: fpu lahf_lm\nbugs\t\t: hypervisor\n"));
	}
}
