use super::env_checker::EnvConflict;
use crate::config::get_app_config_dir;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;

#[cfg(target_os = "windows")]
use winreg::enums::*;
#[cfg(target_os = "windows")]
use winreg::RegKey;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub backup_path: String,
    pub timestamp: String,
    pub conflicts: Vec<EnvConflict>,
}

pub fn delete_env_vars(conflicts: Vec<EnvConflict>) -> Result<BackupInfo, String> {
    let backup_info = create_backup(&conflicts)?;

    // 文件来源从下往上删：删掉一行不会让后面要删的行号错位
    #[cfg(target_os = "windows")]
    let ordered: Vec<&EnvConflict> = conflicts.iter().collect();
    #[cfg(not(target_os = "windows"))]
    let ordered = {
        let mut ordered: Vec<&EnvConflict> = conflicts.iter().collect();
        ordered.sort_by_key(|conflict| {
            std::cmp::Reverse(
                parse_file_source_path(&conflict.source_path).map_or(0, |(_, line)| line),
            )
        });
        ordered
    };
    for conflict in ordered {
        delete_single_env(conflict).map_err(|error| {
            format!(
                "删除环境变量失败: {}. 备份已保存到: {}",
                error, backup_info.backup_path
            )
        })?;
    }

    Ok(backup_info)
}

pub fn restore_from_backup(backup_path: String) -> Result<(), String> {
    let content =
        fs::read_to_string(&backup_path).map_err(|error| format!("读取备份文件失败: {error}"))?;
    let backup_info: BackupInfo =
        serde_json::from_str(&content).map_err(|error| format!("解析备份文件失败: {error}"))?;

    for conflict in &backup_info.conflicts {
        restore_single_env(conflict)?;
    }

    Ok(())
}

fn create_backup(conflicts: &[EnvConflict]) -> Result<BackupInfo, String> {
    let backup_dir = get_app_config_dir().join("backups");
    fs::create_dir_all(&backup_dir).map_err(|error| format!("创建备份目录失败: {error}"))?;

    let timestamp = Utc::now().format("%Y%m%d_%H%M%S").to_string();
    let backup_file = backup_dir.join(format!("env-backup-{timestamp}.json"));
    let backup_info = BackupInfo {
        backup_path: backup_file.to_string_lossy().to_string(),
        timestamp,
        conflicts: conflicts.to_vec(),
    };

    let json = serde_json::to_string_pretty(&backup_info)
        .map_err(|error| format!("序列化备份数据失败: {error}"))?;
    fs::write(&backup_file, json).map_err(|error| format!("写入备份文件失败: {error}"))?;

    Ok(backup_info)
}

#[cfg(target_os = "windows")]
fn delete_single_env(conflict: &EnvConflict) -> Result<(), String> {
    if conflict.source_type != "system" {
        return Err(format!("未知的环境变量来源类型: {}", conflict.source_type));
    }

    if conflict.source_path.contains("HKEY_CURRENT_USER") {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags("Environment", KEY_ALL_ACCESS)
            .map_err(|error| format!("打开注册表失败: {error}"))?;
        hkcu.delete_value(&conflict.var_name)
            .map_err(|error| format!("删除注册表项失败: {error}"))?;
        return Ok(());
    }

    if conflict.source_path.contains("HKEY_LOCAL_MACHINE") {
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags(
                "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment",
                KEY_ALL_ACCESS,
            )
            .map_err(|error| format!("打开系统注册表失败 (需要管理员权限): {error}"))?;
        hklm.delete_value(&conflict.var_name)
            .map_err(|error| format!("删除系统注册表项失败: {error}"))?;
        return Ok(());
    }

    Err(format!("未知的环境变量来源路径: {}", conflict.source_path))
}

/// 解析 `path:line`：只切最后一个冒号，路径本身可以带冒号。
#[cfg(not(target_os = "windows"))]
fn parse_file_source_path(source_path: &str) -> Result<(&str, usize), String> {
    let (file_path, line_num) = source_path
        .rsplit_once(':')
        .ok_or_else(|| "无效的文件路径格式".to_string())?;

    if file_path.is_empty() {
        return Err("无效的文件路径格式".to_string());
    }

    let line_num = line_num
        .parse::<usize>()
        .map_err(|_| "无效的文件路径格式".to_string())?;

    Ok((file_path, line_num))
}

#[cfg(not(target_os = "windows"))]
fn delete_single_env(conflict: &EnvConflict) -> Result<(), String> {
    match conflict.source_type.as_str() {
        "file" => {
            let (file_path, line_num) = parse_file_source_path(&conflict.source_path)?;
            let content = fs::read_to_string(file_path)
                .map_err(|error| format!("读取文件失败 {file_path}: {error}"))?;

            // 只删列出的那一行；保留的行各带自己的换行符，CRLF 与文件末尾换行都不变
            let mut lines: Vec<&str> = content.split_inclusive('\n').collect();
            let sets_var = |line: &str| {
                let trimmed = line.trim();
                let export_line = trimmed.strip_prefix("export ").unwrap_or(trimmed);
                export_line
                    .find('=')
                    .is_some_and(|eq_pos| export_line[..eq_pos].trim() == conflict.var_name)
            };
            // 那一行已不再设置这个变量，说明检测之后文件改过
            let index = line_num
                .checked_sub(1)
                .filter(|&index| lines.get(index).is_some_and(|line| sets_var(line)))
                .ok_or_else(|| {
                    format!(
                        "{file_path} 第 {line_num} 行已不再设置 {}，文件可能已被修改，请重新检测",
                        conflict.var_name
                    )
                })?;
            lines.remove(index);

            fs::write(file_path, lines.concat())
                .map_err(|error| format!("写入文件失败 {file_path}: {error}"))?;
            Ok(())
        }
        "system" => Ok(()),
        _ => Err(format!("未知的环境变量来源类型: {}", conflict.source_type)),
    }
}

#[cfg(target_os = "windows")]
fn restore_single_env(conflict: &EnvConflict) -> Result<(), String> {
    if conflict.source_type != "system" {
        return Err(format!(
            "无法恢复类型为 {} 的环境变量",
            conflict.source_type
        ));
    }

    if conflict.source_path.contains("HKEY_CURRENT_USER") {
        let (hkcu, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey("Environment")
            .map_err(|error| format!("打开注册表失败: {error}"))?;
        hkcu.set_value(&conflict.var_name, &conflict.var_value)
            .map_err(|error| format!("恢复注册表项失败: {error}"))?;
        return Ok(());
    }

    if conflict.source_path.contains("HKEY_LOCAL_MACHINE") {
        let (hklm, _) = RegKey::predef(HKEY_LOCAL_MACHINE)
            .create_subkey("SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment")
            .map_err(|error| format!("打开系统注册表失败 (需要管理员权限): {error}"))?;
        hklm.set_value(&conflict.var_name, &conflict.var_value)
            .map_err(|error| format!("恢复系统注册表项失败: {error}"))?;
        return Ok(());
    }

    Err(format!("未知的环境变量来源路径: {}", conflict.source_path))
}

#[cfg(not(target_os = "windows"))]
fn restore_single_env(conflict: &EnvConflict) -> Result<(), String> {
    if conflict.source_type != "file" {
        return Err(format!(
            "无法恢复类型为 {} 的环境变量",
            conflict.source_type
        ));
    }

    let (file_path, _) = parse_file_source_path(&conflict.source_path)?;
    let mut content = fs::read_to_string(file_path)
        .map_err(|error| format!("读取文件失败 {file_path}: {error}"))?;
    content.push_str(&format!(
        "\nexport {}={}",
        conflict.var_name, conflict.var_value
    ));
    fs::write(file_path, content).map_err(|error| format!("写入文件失败 {file_path}: {error}"))?;
    Ok(())
}

#[cfg(all(test, not(target_os = "windows")))]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn file_source_path_parser_preserves_colons_in_path() {
        assert_eq!(
            parse_file_source_path("/tmp/cc:test/.zshrc:8"),
            Ok(("/tmp/cc:test/.zshrc", 8))
        );
        assert!(parse_file_source_path("/tmp/.zshrc:not-a-line").is_err());
    }

    #[test]
    fn delete_and_restore_file_env_with_colon_in_path() {
        let temp = tempdir().expect("create temp directory");
        let colon_dir = temp.path().join("foo:bar");
        fs::create_dir(&colon_dir).expect("create colon directory");
        let file_path = colon_dir.join(".zshrc");
        fs::write(&file_path, "export OPENAI_API_KEY=original\n").expect("write shell config");

        let conflict = EnvConflict {
            var_name: "OPENAI_API_KEY".to_string(),
            var_value: "original".to_string(),
            source_type: "file".to_string(),
            source_path: format!("{}:1", file_path.display()),
        };

        delete_single_env(&conflict).expect("delete variable from shell config");
        let deleted = fs::read_to_string(&file_path).expect("read updated shell config");
        assert!(!deleted.contains("OPENAI_API_KEY"));

        restore_single_env(&conflict).expect("restore variable to shell config");
        let restored = fs::read_to_string(&file_path).expect("read restored shell config");
        assert!(restored.contains("export OPENAI_API_KEY=original"));
    }

    #[test]
    fn delete_file_env_keeps_the_other_lines_and_their_endings() {
        let temp = tempdir().expect("create temp directory");
        let file_path = temp.path().join(".zshrc");

        for (before, after) in [
            (
                "export OPENAI_API_KEY=original\nexport EDITOR=vim\nalias ll='ls -l'\n",
                "export EDITOR=vim\nalias ll='ls -l'\n",
            ),
            (
                "export OPENAI_API_KEY=original\r\nexport EDITOR=vim\r\n",
                "export EDITOR=vim\r\n",
            ),
            (
                "export OPENAI_API_KEY=original\nexport EDITOR=vim",
                "export EDITOR=vim",
            ),
        ] {
            fs::write(&file_path, before).expect("write shell config");
            let conflict = EnvConflict {
                var_name: "OPENAI_API_KEY".to_string(),
                var_value: "original".to_string(),
                source_type: "file".to_string(),
                source_path: format!("{}:1", file_path.display()),
            };

            delete_single_env(&conflict).expect("delete variable from shell config");
            assert_eq!(
                fs::read_to_string(&file_path).expect("read updated shell config"),
                after
            );
        }
    }

    fn file_conflict(path: &std::path::Path, var_name: &str, line: usize) -> EnvConflict {
        EnvConflict {
            var_name: var_name.to_string(),
            var_value: String::new(),
            source_type: "file".to_string(),
            source_path: format!("{}:{line}", path.display()),
        }
    }

    /// 横幅每个 `file:line` 一行；删一行只删那一行，同一变量的其他设置行保留。
    #[test]
    #[serial_test::serial]
    fn deleting_a_selected_line_keeps_other_lines_setting_the_same_variable() {
        let home = crate::test_support::TempUserHome::new();
        let rc = home.path().join(".zshrc");
        fs::write(
            &rc,
            "export OPENAI_API_KEY=first\nif true; then\n  export OPENAI_API_KEY=second\nfi\n",
        )
        .unwrap();

        delete_env_vars(vec![file_conflict(&rc, "OPENAI_API_KEY", 1)]).expect("delete");

        assert_eq!(
            fs::read_to_string(&rc).unwrap(),
            "if true; then\n  export OPENAI_API_KEY=second\nfi\n"
        );
    }

    /// 同一文件的多行按列出的行精确删除，与传入顺序无关。
    #[test]
    #[serial_test::serial]
    fn deleting_several_lines_of_one_file_removes_exactly_those_lines() {
        let home = crate::test_support::TempUserHome::new();
        let rc = home.path().join(".zshrc");
        fs::write(
            &rc,
            "export OPENAI_API_KEY=a\nexport KEEP=1\nexport OPENAI_BASE_URL=b\nexport KEEP2=2\n",
        )
        .unwrap();

        delete_env_vars(vec![
            file_conflict(&rc, "OPENAI_API_KEY", 1),
            file_conflict(&rc, "OPENAI_BASE_URL", 3),
        ])
        .expect("delete");

        assert_eq!(
            fs::read_to_string(&rc).unwrap(),
            "export KEEP=1\nexport KEEP2=2\n"
        );
    }

    /// 检测之后文件改过、列出的那一行已不再设置该变量：拒绝删除，不误删别的行。
    #[test]
    #[serial_test::serial]
    fn a_line_that_no_longer_sets_the_variable_is_not_deleted() {
        let home = crate::test_support::TempUserHome::new();
        let rc = home.path().join(".zshrc");
        let original = "export KEEP=1\nexport OPENAI_API_KEY=a\n";
        fs::write(&rc, original).unwrap();

        assert!(delete_env_vars(vec![file_conflict(&rc, "OPENAI_API_KEY", 1)]).is_err());
        assert_eq!(fs::read_to_string(&rc).unwrap(), original);
    }
}
