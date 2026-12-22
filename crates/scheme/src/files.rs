use crate::{
    Error, ErrorKind, Number, Result,
    heap::{Object, Value},
    primitives::Action,
    vm::Vm,
};
use alloc::{boxed::Box, collections::VecDeque, string::String, sync::Arc, vec, vec::Vec};
use num_traits::ToPrimitive;

#[derive(Clone, Copy, Debug)]
pub struct FileOptions {
    pub input: bool,
    pub output: bool,
    pub no_create: bool,
    pub no_fail: bool,
    pub no_truncate: bool,
}
#[derive(Clone, Copy, Debug)]
pub enum FileErrorKind {
    NotFound,
    AlreadyExists,
    Protection,
    /// 底层文件系统只读。打开和删除分别产生对应的 R6RS 文件条件。
    ReadOnly,
    Filename,
    Read,
    Write,
}
#[derive(Debug)]
pub struct FileError {
    pub kind: FileErrorKind,
    pub message: String,
}
impl core::fmt::Display for FileError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(&self.message)
    }
}
impl core::error::Error for FileError {}
pub type FileResult<T> = core::result::Result<T, FileError>;
/// 设备宿主可提供闪存、VFS 或其他字节存储；句柄由求值会话拥有。
pub trait FileHandle: Send {
    fn read(&mut self, data: &mut [u8]) -> FileResult<usize>;
    fn write(&mut self, data: &[u8]) -> FileResult<usize>;
    fn position(&mut self) -> FileResult<u64>;
    fn seek(&mut self, position: u64) -> FileResult<()>;
    /// 消费句柄，关闭失败后也不能再次使用。旧驱动默认通过Drop释放资源。
    fn close(self: Box<Self>) -> FileResult<()> {
        Ok(())
    }
}
pub trait FileSystem: Send + Sync {
    fn open(&self, filename: &str, options: FileOptions) -> FileResult<Box<dyn FileHandle>>;
    fn exists(&self, filename: &str) -> FileResult<bool>;
    fn delete(&self, filename: &str) -> FileResult<()>;
}
/// 可克隆的文件系统能力。内建后端以一次可失败分配发布；宿主 Arc 可无分配接入。
#[derive(Clone)]
pub struct FileSystemHandle(FileSystemBackend);

#[derive(Clone)]
enum FileSystemBackend {
    Host(Arc<dyn FileSystem>),
    #[cfg(feature = "std")]
    Os(triomphe::Arc<DirectoryFiles>),
}

impl From<Arc<dyn FileSystem>> for FileSystemHandle {
    fn from(value: Arc<dyn FileSystem>) -> Self {
        Self(FileSystemBackend::Host(value))
    }
}

impl<T: FileSystem + 'static> From<Arc<T>> for FileSystemHandle {
    fn from(value: Arc<T>) -> Self {
        Self(FileSystemBackend::Host(value))
    }
}

impl core::ops::Deref for FileSystemHandle {
    type Target = dyn FileSystem;
    fn deref(&self) -> &Self::Target {
        match &self.0 {
            FileSystemBackend::Host(host) => &**host,
            #[cfg(feature = "std")]
            FileSystemBackend::Os(os) => &**os,
        }
    }
}
#[cfg(feature = "std")]
#[derive(Default)]
pub struct OsFileSystem;
#[cfg(feature = "std")]
struct DirectoryFiles(Option<std::path::PathBuf>);

#[cfg(feature = "std")]
impl OsFileSystem {
    fn try_arc(value: DirectoryFiles) -> core::result::Result<FileSystemHandle, ()> {
        #[cfg(feature = "test-support")]
        if crate::runtime_costs::consume_filesystem_arc_failure() {
            return Err(());
        }
        triomphe::Arc::try_new(value)
            .map(|value| FileSystemHandle(FileSystemBackend::Os(value)))
            .map_err(|_| ())
    }

    pub(crate) fn try_default() -> Result<FileSystemHandle> {
        let filesystem = Self::try_arc(DirectoryFiles(None))
            .map_err(|_| Error::allocation_failed("File system handle allocation failed"))?;
        Ok(filesystem)
    }

    /// 相对文件名从指定目录解析。绝对文件名按原路径访问。
    /// 相对目录会先通过 std 获取当前目录；要求可恢复内存拒绝的宿主应传入绝对目录，
    /// 避免标准库 current_dir 内部的非可失败缓冲区分配；也可改用 in_directory_from。
    pub fn in_directory(
        directory: impl AsRef<std::path::Path>,
    ) -> std::io::Result<FileSystemHandle> {
        let path = directory.as_ref();
        if path.is_absolute() {
            Self::in_directory_from(path, path)
        } else {
            Self::in_directory_from(std::env::current_dir()?, path)
        }
    }

    /// 以宿主提供的绝对基准目录解析相对目录，全程不查询进程 CWD。
    /// 路径存储及共享块分配拒绝返回 OutOfMemory；错误构造不分配。
    pub fn in_directory_from(
        base: impl AsRef<std::path::Path>,
        directory: impl AsRef<std::path::Path>,
    ) -> std::io::Result<FileSystemHandle> {
        let base = base.as_ref();
        let path = directory.as_ref();
        if !path.is_absolute() && !base.is_absolute() {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let base = (!path.is_absolute()).then_some(base);
        let bytes = path
            .as_os_str()
            .len()
            .checked_add(base.map_or(0, |p| p.as_os_str().len()))
            .and_then(|len| len.checked_add(1))
            .ok_or(std::io::ErrorKind::OutOfMemory)?;
        let mut directory = std::path::PathBuf::new();
        directory
            .try_reserve(bytes)
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::OutOfMemory))?;
        if let Some(base) = base {
            directory.push(base);
        }
        directory.push(path);
        let filesystem = Self::try_arc(DirectoryFiles(Some(directory)))
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::OutOfMemory))?;
        Ok(filesystem)
    }
}
#[cfg(feature = "std")]
fn os_error(error: std::io::Error) -> FileError {
    let kind = match error.kind() {
        std::io::ErrorKind::NotFound => FileErrorKind::NotFound,
        std::io::ErrorKind::AlreadyExists => FileErrorKind::AlreadyExists,
        std::io::ErrorKind::ReadOnlyFilesystem => FileErrorKind::ReadOnly,
        std::io::ErrorKind::PermissionDenied => FileErrorKind::Protection,
        _ => FileErrorKind::Filename,
    };
    // Formatting an OS error directly can allocate a platform message internally.
    let message = match error.raw_os_error() {
        Some(code) => Error::try_formatted_message(
            ErrorKind::Io,
            format_args!("{} (os error {code})", error.kind()),
        ),
        None => Error::try_formatted_message(ErrorKind::Io, format_args!("{}", error.kind())),
    };
    FileError {
        kind,
        message: message.message,
    }
}
#[cfg(feature = "std")]
impl FileHandle for std::fs::File {
    fn read(&mut self, data: &mut [u8]) -> FileResult<usize> {
        std::io::Read::read(self, data).map_err(os_error)
    }
    fn write(&mut self, data: &[u8]) -> FileResult<usize> {
        std::io::Write::write(self, data).map_err(os_error)
    }
    fn position(&mut self) -> FileResult<u64> {
        std::io::Seek::stream_position(self).map_err(os_error)
    }
    fn seek(&mut self, position: u64) -> FileResult<()> {
        std::io::Seek::seek(self, std::io::SeekFrom::Start(position))
            .map(|_| ())
            .map_err(os_error)
    }
    fn close(self: Box<Self>) -> FileResult<()> {
        close_os_file(*self)
    }
}
#[cfg(feature = "std")]
fn close_os_file(file: std::fs::File) -> FileResult<()> {
    #[cfg(unix)]
    {
        use std::os::fd::IntoRawFd;
        // 所有权已经移出File；即使close被信号中断也不重试，避免关闭复用的描述符。
        nix::unistd::close(file.into_raw_fd())
            .map_err(|cause| os_error(std::io::Error::from_raw_os_error(cause as i32)))
    }
    #[cfg(not(unix))]
    {
        drop(file);
        Ok(())
    }
}

// 在可能创建或截断文件的系统调用之前预留句柄空间。
#[cfg(feature = "std")]
struct FileSlot(Option<std::fs::File>);
#[cfg(feature = "std")]
impl FileSlot {
    fn reserve() -> Result<Box<Self>> {
        <Box<_> as fallible_collections::FallibleBox<_>>::try_new(Self(None))
            .map_err(|_| Error::allocation_failed("File handle allocation failed"))
    }
    fn file(&mut self) -> &mut std::fs::File {
        self.0.as_mut().expect("opened file slot")
    }
}
#[cfg(feature = "std")]
impl FileHandle for FileSlot {
    fn read(&mut self, data: &mut [u8]) -> FileResult<usize> {
        self.file().read(data)
    }
    fn write(&mut self, data: &[u8]) -> FileResult<usize> {
        self.file().write(data)
    }
    fn position(&mut self) -> FileResult<u64> {
        self.file().position()
    }
    fn seek(&mut self, position: u64) -> FileResult<()> {
        self.file().seek(position)
    }
    fn close(self: Box<Self>) -> FileResult<()> {
        close_os_file(self.0.expect("opened file slot"))
    }
}
impl FileSystemHandle {
    fn open_for_vm(
        &self,
        filename: &str,
        options: FileOptions,
    ) -> Result<FileResult<Box<dyn FileHandle>>> {
        match &self.0 {
            FileSystemBackend::Host(host) => Ok(host.open(filename, options)),
            #[cfg(feature = "std")]
            FileSystemBackend::Os(os) => {
                let path = os.resolve(filename, true)?;
                Ok(DirectoryFiles::open_reserved(
                    &path,
                    filename,
                    options,
                    FileSlot::reserve()?,
                ))
            }
        }
    }
    fn query_for_vm(&self, filename: &str, exists: bool) -> Result<FileResult<Value>> {
        match &self.0 {
            FileSystemBackend::Host(host) if exists => {
                Ok(host.exists(filename).map(Value::Boolean))
            }
            FileSystemBackend::Host(host) => Ok(host.delete(filename).map(|_| Value::Unspecified)),
            #[cfg(feature = "std")]
            FileSystemBackend::Os(os) => {
                let path = os.resolve(filename, exists)?;
                Ok(if exists {
                    DirectoryFiles::exists_resolved(&path, filename).map(Value::Boolean)
                } else {
                    os.delete_resolved(&path, filename)
                        .map(|_| Value::Unspecified)
                })
            }
        }
    }
}
#[cfg(feature = "std")]
impl DirectoryFiles {
    fn path_error(error: std::io::Error) -> FileError {
        let blocked = error.kind() == std::io::ErrorKind::NotADirectory;
        let mut result = os_error(error);
        if blocked {
            result.kind = FileErrorKind::NotFound;
        }
        result
    }

    fn resolve<'a>(
        &self,
        filename: &'a str,
        lookup: bool,
    ) -> Result<alloc::borrow::Cow<'a, std::path::Path>> {
        let filename = if lookup
            && filename.ends_with(std::path::is_separator)
            && std::path::Path::new(filename).parent().is_some()
        {
            filename.trim_end_matches(std::path::is_separator)
        } else {
            filename
        };
        let path = std::path::Path::new(filename);
        match &self.0 {
            Some(base) if !filename.is_empty() && !path.is_absolute() => {
                let denied = || Error::allocation_failed("File path allocation failed");
                let len = base
                    .as_os_str()
                    .len()
                    .checked_add(filename.len())
                    .and_then(|n| n.checked_add(1))
                    .ok_or_else(denied)?;
                let mut joined = std::path::PathBuf::new();
                joined.try_reserve(len).map_err(|_| denied())?;
                joined.push(base);
                joined.push(path);
                Ok(alloc::borrow::Cow::Owned(joined))
            }
            _ => Ok(alloc::borrow::Cow::Borrowed(path)),
        }
    }
    fn path_allocation(error: Error) -> FileError {
        FileError {
            kind: FileErrorKind::Filename,
            message: error.message,
        }
    }
    fn lookup_path(path: &std::path::Path, filename: &str) -> std::io::Result<bool> {
        let directory_only = filename.ends_with(std::path::is_separator);
        match platform::directory(path, true) {
            Ok(is_directory) => Ok(!directory_only || is_directory),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }
}
#[cfg(feature = "std")]
impl FileSystem for OsFileSystem {
    fn open(&self, filename: &str, options: FileOptions) -> FileResult<Box<dyn FileHandle>> {
        DirectoryFiles(None).open(filename, options)
    }
    fn exists(&self, filename: &str) -> FileResult<bool> {
        DirectoryFiles(None).exists(filename)
    }
    fn delete(&self, filename: &str) -> FileResult<()> {
        DirectoryFiles(None).delete(filename)
    }
}
#[cfg(feature = "std")]
impl DirectoryFiles {
    fn open_reserved(
        path: &std::path::Path,
        filename: &str,
        options: FileOptions,
        mut slot: Box<FileSlot>,
    ) -> FileResult<Box<dyn FileHandle>> {
        if filename.ends_with(std::path::is_separator) {
            use std::io::ErrorKind;
            let kind = if !Self::lookup_path(path, filename).map_err(Self::path_error)? {
                ErrorKind::NotFound
            } else if options.output && !options.no_create && !options.no_fail {
                ErrorKind::AlreadyExists
            } else {
                ErrorKind::IsADirectory
            };
            return Err(os_error(kind.into()));
        }
        slot.0 = Some(platform::open(path, options).map_err(Self::path_error)?);
        Ok(slot)
    }
}
#[cfg(feature = "std")]
impl FileSystem for DirectoryFiles {
    fn open(&self, filename: &str, options: FileOptions) -> FileResult<Box<dyn FileHandle>> {
        let slot = FileSlot::reserve().map_err(|e| FileError {
            kind: FileErrorKind::Read,
            message: e.message,
        })?;
        let path = self
            .resolve(filename, true)
            .map_err(Self::path_allocation)?;
        Self::open_reserved(&path, filename, options, slot)
    }
    fn exists(&self, filename: &str) -> FileResult<bool> {
        let path = self
            .resolve(filename, true)
            .map_err(Self::path_allocation)?;
        Self::exists_resolved(&path, filename)
    }
    fn delete(&self, filename: &str) -> FileResult<()> {
        let path = self
            .resolve(filename, false)
            .map_err(Self::path_allocation)?;
        self.delete_resolved(&path, filename)
    }
}
#[cfg(feature = "std")]
impl DirectoryFiles {
    fn exists_resolved(path: &std::path::Path, filename: &str) -> FileResult<bool> {
        match Self::lookup_path(path, filename) {
            Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => Ok(false),
            result => result.map_err(os_error),
        }
    }
    fn delete_resolved(&self, path: &std::path::Path, filename: &str) -> FileResult<()> {
        if filename.ends_with(std::path::is_separator) {
            #[cfg(unix)]
            return platform::remove(path, true).map_err(|error| {
                // rmdir can also report ENOTDIR for the final file or symlink.
                if error.kind() == std::io::ErrorKind::NotADirectory
                    && self.resolve(filename, true).is_ok_and(|resolved| {
                        Self::lookup_path(&resolved, filename)
                            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotADirectory)
                    })
                {
                    Self::path_error(error)
                } else {
                    os_error(error)
                }
            });
            #[cfg(not(unix))]
            return Err(os_error(std::io::ErrorKind::Unsupported.into()));
        }
        let directory = platform::directory(path, false).map_err(Self::path_error)?;
        platform::remove(path, directory).map_err(os_error)
    }
}

#[cfg(all(feature = "std", not(target_os = "linux")))]
mod platform {
    use super::FileOptions;
    use std::{fs, io, path::Path};
    pub(super) fn open(path: &Path, options: FileOptions) -> io::Result<fs::File> {
        let mut flags = fs::OpenOptions::new();
        flags.read(options.input).write(options.output);
        if options.output {
            flags.truncate(!options.no_truncate);
            if !options.no_create {
                if options.no_fail {
                    flags.create(true);
                } else {
                    flags.create_new(true);
                }
            }
        }
        flags.open(path)
    }
    pub(super) fn directory(path: &Path, follow: bool) -> io::Result<bool> {
        if follow {
            return fs::metadata(path).map(|metadata| metadata.is_dir());
        }
        let kind = fs::symlink_metadata(path)?.file_type();
        #[cfg(windows)]
        let directory = {
            use std::os::windows::fs::FileTypeExt;
            kind.is_dir() || kind.is_symlink_dir()
        };
        #[cfg(not(windows))]
        let directory = kind.is_dir();
        Ok(directory)
    }
    pub(super) fn remove(path: &Path, directory: bool) -> io::Result<()> {
        if directory {
            fs::remove_dir(path)
        } else {
            fs::remove_file(path)
        }
    }
}

#[cfg(all(feature = "std", target_os = "linux"))]
mod platform {
    use super::FileOptions;
    use nix::{
        errno::Errno,
        fcntl::{self, OFlag},
        sys::stat::{self, Mode, SFlag},
        unistd::{self, UnlinkatFlags},
    };
    use std::{ffi::CStr, fs::File, io, os::unix::ffi::OsStrExt, path::Path};

    // 直接传 CStr，避免 std 和 nix 对长路径执行不可恢复的 CString 分配。
    #[inline(never)]
    fn converted<const N: usize, T>(
        bytes: &[u8],
        op: impl FnOnce(&CStr) -> nix::Result<T>,
    ) -> io::Result<T> {
        if bytes.len() >= N {
            return Err(Errno::ENAMETOOLONG.into());
        }
        let mut buf = [0u8; N];
        buf[..bytes.len()].copy_from_slice(bytes);
        let name = CStr::from_bytes_with_nul(&buf[..=bytes.len()])
            .map_err(|_| io::ErrorKind::InvalidInput)?;
        op(name).map_err(Into::into)
    }
    fn with_name<T>(path: &Path, op: impl FnOnce(&CStr) -> nix::Result<T>) -> io::Result<T> {
        let bytes = path.as_os_str().as_bytes();
        if bytes.len() < 256 {
            converted::<256, _>(bytes, op)
        } else {
            converted::<{ nix::libc::PATH_MAX as usize }, _>(bytes, op)
        }
    }
    pub(super) fn open(path: &Path, options: FileOptions) -> io::Result<File> {
        let mut flags = OFlag::O_CLOEXEC
            | match (options.input, options.output) {
                (true, false) => OFlag::O_RDONLY,
                (false, true) => OFlag::O_WRONLY,
                (true, true) => OFlag::O_RDWR,
                (false, false) => return Err(Errno::EINVAL.into()),
            };
        if options.output {
            if !options.no_create {
                flags |= OFlag::O_CREAT;
                if !options.no_fail {
                    flags |= OFlag::O_EXCL;
                }
            }
            if !options.no_truncate && !flags.contains(OFlag::O_EXCL) {
                flags |= OFlag::O_TRUNC;
            }
        }
        with_name(path, |name| {
            loop {
                match fcntl::open(name, flags, Mode::from_bits_truncate(0o666)) {
                    Err(Errno::EINTR) => continue,
                    result => break result.map(File::from),
                }
            }
        })
    }
    pub(super) fn directory(path: &Path, follow: bool) -> io::Result<bool> {
        with_name(path, |name| {
            let meta = if follow {
                stat::stat(name)?
            } else {
                stat::lstat(name)?
            };
            Ok(SFlag::from_bits_truncate(meta.st_mode) & SFlag::S_IFMT == SFlag::S_IFDIR)
        })
    }
    pub(super) fn remove(path: &Path, directory: bool) -> io::Result<()> {
        with_name(path, |name| {
            unistd::unlinkat(
                fcntl::AT_FDCWD,
                name,
                if directory {
                    UnlinkatFlags::RemoveDir
                } else {
                    UnlinkatFlags::NoRemoveDir
                },
            )
        })
    }

    #[test]
    fn path_buffers_use_byte_length_and_reject_interior_nul() {
        for n in [0, 1, 255, 256, 512, 1023, 1024, 4095, 4096] {
            let bytes = alloc::vec![0xff;n];
            let result = with_name(Path::new(std::ffi::OsStr::from_bytes(&bytes)), |name| {
                Ok(name.to_bytes() == bytes)
            });
            if n < 4096 {
                assert!(result.unwrap());
            } else {
                assert_eq!(
                    result.unwrap_err().raw_os_error(),
                    Some(nix::libc::ENAMETOOLONG)
                );
            }
        }
        assert_eq!(
            with_name(Path::new("x\0y"), |_| Ok(())).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}
struct Entry {
    handle: Box<dyn FileHandle>,
    port: Value,
    output: bool,
}
struct Opening {
    id: usize,
    transcode: bool,
    ready: bool,
}
#[cfg_attr(not(feature = "std"), derive(Default))]
pub(crate) struct Session {
    pub filesystem: Option<FileSystemHandle>,
    // 句柄编号单调递增。先预留再打开文件，按编号顺序关闭。
    handles: VecDeque<(usize, Entry)>,
    opening: Option<Opening>,
    serial: usize,
    root_cursor: Option<FileRoots>,
}

struct FileRoots {
    after: Option<usize>,
    complete: bool,
    failed: bool,
}
#[cfg(feature = "std")]
impl Default for Session {
    fn default() -> Self {
        Self::try_default().expect("file session allocation failed; use Vm::new")
    }
}
impl Session {
    /// 零分配空文件会话（禁用文件系统或 `no_std` 共享模板 VM 使用）。
    pub(crate) fn empty() -> Self {
        Self {
            filesystem: None,
            handles: VecDeque::new(),
            opening: None,
            serial: 0,
            root_cursor: None,
        }
    }

    #[cfg(feature = "std")]
    pub(crate) fn try_default() -> Result<Self> {
        let filesystem = OsFileSystem::try_arc(DirectoryFiles(None))
            .map_err(|_| Error::allocation_failed("File system session allocation failed"))?;
        Ok(Self {
            filesystem: Some(filesystem),
            handles: VecDeque::new(),
            opening: None,
            serial: 0,
            root_cursor: None,
        })
    }
    #[cfg(not(feature = "std"))]
    pub(crate) fn try_default() -> Result<Self> {
        Ok(Self::default())
    }

    fn handle_index(&self, id: usize) -> Option<usize> {
        self.handles.binary_search_by_key(&id, |(key, _)| *key).ok()
    }
    fn handle_mut(&mut self, id: usize) -> Option<&mut Entry> {
        let index = self.handle_index(id)?;
        Some(&mut self.handles[index].1)
    }
    fn publish_handle(&mut self, id: usize, entry: Entry) {
        debug_assert!(self.handles.len() < self.handles.capacity());
        debug_assert!(self.handles.back().is_none_or(|(key, _)| *key < id));
        self.root_cursor = None;
        self.handles.push_back((id, entry));
    }
    #[cfg(test)]
    fn insert_handle(&mut self, id: usize, entry: Entry) {
        self.root_cursor = None;
        if let Some(index) = self.handle_index(id) {
            self.handles[index].1 = entry;
        } else {
            self.handles.try_reserve(1).unwrap();
            self.publish_handle(id, entry);
        }
    }
    fn remove_handle(&mut self, id: usize) -> Option<Entry> {
        if self.opening.as_ref().is_some_and(|open| open.id == id) {
            self.opening = None;
        }
        self.root_cursor = None;
        let index = self.handle_index(id)?;
        self.handles.remove(index).map(|(_, entry)| entry)
    }
    // %open-file 先取得句柄，再设置缓冲模式和可选转码器。最后一步成功后才交付。
    pub(crate) fn finish_port(&mut self, id: Option<usize>, transcoded: bool) {
        if let Some(open) = &mut self.opening {
            if Some(open.id) == id && open.transcode == transcoded {
                open.ready = true;
            }
        }
    }
    pub(crate) fn commit_opening(&mut self) {
        if self.opening.as_ref().is_some_and(|open| open.ready) {
            self.opening = None;
        }
    }
    fn associate(&mut self, id: usize, port: Value) -> Result<()> {
        let entry = self
            .handle_mut(id)
            .ok_or_else(|| assertion("Closed file handle"))?;
        entry.port = port;
        self.root_cursor = None;
        Ok(())
    }
    fn take_next(&mut self) -> Option<Entry> {
        self.root_cursor = None;
        self.handles.pop_front().map(|(_, entry)| entry)
    }
    pub(crate) fn root_trace_valid(&self) -> bool {
        self.root_cursor
            .as_ref()
            .is_some_and(|cursor| !cursor.failed)
    }
    pub(crate) fn discard_root_trace(&mut self) {
        self.root_cursor = None;
    }
    pub(crate) fn begin_root_trace(&mut self) {
        self.root_cursor = Some(FileRoots {
            after: None,
            complete: false,
            failed: false,
        });
    }
    pub(crate) fn advance_roots(
        &mut self,
        out: &mut impl crate::gc_work::TraceSink<Value>,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<bool> {
        let mut cursor = self
            .root_cursor
            .take()
            .ok_or_else(|| Error::try_message(ErrorKind::State, "File root trace invalidated"))?;
        let result = (|| {
            if cursor.failed {
                return Err(Error::try_message(
                    ErrorKind::State,
                    "Failed file root trace",
                ));
            }
            out.check()?;
            if let Some(token) = cancellation {
                token.check()?;
            }
            if cursor.complete {
                return Ok(true);
            }
            let start = cursor.after.map_or(0, |last| {
                self.handles.partition_point(|(id, _)| *id <= last)
            });
            let mut after = cursor.after;
            let mut visits = 0;
            // Seek by key; do not replay the prefix on every page. No handle
            // borrow or host callback is retained or invoked by the cursor.
            for (id, entry) in self.handles.range(start..).take(64) {
                out.push(entry.port.clone());
                out.check()?;
                after = Some(*id);
                visits += 1;
            }
            if let Some(token) = cancellation {
                token.check()?;
            }
            cursor.after = after;
            cursor.complete = visits < 64;
            Ok(cursor.complete)
        })();
        if result.is_err() {
            cursor.failed = true;
        }
        self.root_cursor = Some(cursor);
        result
    }
    #[cfg(test)]
    pub(crate) fn trace_roots(
        &mut self,
        out: &mut impl crate::gc_work::TraceSink<Value>,
        cancellation: Option<&crate::Cancellation>,
    ) -> Result<()> {
        self.begin_root_trace();
        let result = (|| {
            while !self.advance_roots(out, cancellation)? {}
            Ok(())
        })();
        self.root_cursor = None;
        result
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        while let Some(entry) = self.take_next() {
            let _ = entry.handle.close();
        }
    }
}

fn file_message(vm: &mut Vm, text: &str) -> Result<Value> {
    let mut chars = Vec::new();
    chars
        .try_reserve_exact(text.chars().count())
        .map_err(|_| Error::allocation_failed("File condition message allocation failed"))?;
    chars.extend(text.chars());
    vm.heap.alloc(Object::String(chars, false))
}

fn close_failure(vm: &mut Vm, port: Value, output: bool, cause: FileError) -> Error {
    let mut error = Error::try_message(ErrorKind::Io, &cause.message);
    error.set_owned_cause(cause);
    let condition = (|| {
        let category = vm.condition(if output { "&i/o-write" } else { "&i/o-read" }, Vec::new())?;
        let port = vm.condition("&i/o-port", crate::vm::return_bundle([port])?)?;
        let message = file_message(vm, &error.message)?;
        let message = vm.condition("&message", crate::vm::return_bundle([message])?)?;
        vm.compound_condition(crate::vm::return_bundle([category, port, message])?)
    })();
    match condition.and_then(|condition| vm.roots.keep_condition(condition)) {
        Ok(condition) => error.condition = Some(condition),
        Err(cleanup) => return cleanup.with_cleanup(error),
    }
    error
}

impl Vm {
    pub(crate) fn abort_opening(&mut self, failure: Error) -> Error {
        let Some(open) = self.files.opening.take() else {
            return failure;
        };
        let Some(entry) = self.files.remove_handle(open.id) else {
            return failure;
        };
        match entry.handle.close() {
            Ok(()) => failure,
            Err(cause) => {
                failure.with_cleanup(close_failure(self, entry.port, entry.output, cause))
            }
        }
    }
    pub(crate) fn close_files(&mut self) -> Result<()> {
        self.files.opening = None;
        let mut outcome = Ok(());
        while let Some(entry) = self.files.take_next() {
            let closed = entry
                .handle
                .close()
                .map_err(|cause| close_failure(self, entry.port, entry.output, cause));
            outcome = crate::error::merge_cleanup(outcome, closed);
        }
        outcome
    }
}
pub(crate) const NAMES: &[&str] = &["file-exists?", "delete-file"];
pub(crate) const INTERNAL: &[&str] = &[
    "%file-open",
    "%file-read",
    "%file-write",
    "%file-position",
    "%file-seek",
    "%file-close",
    "%file-associate",
    "%current-port-set!",
];
fn assertion(message: &str) -> Error {
    Error::try_message(ErrorKind::Assertion, message)
}
fn path(vm: &Vm, value: &Value) -> Result<String> {
    match vm.heap.get(value) {
        Ok(Object::String(chars, _)) => {
            let mut filename = String::new();
            filename
                .try_reserve_exact(chars.iter().map(|c| c.len_utf8()).sum())
                .map_err(|_| Error::allocation_failed("Filename allocation failed"))?;
            filename.extend(chars);
            Ok(filename)
        }
        _ => Err(assertion("Expected filename string")),
    }
}
fn failure(vm: &mut Vm, operation: &str, filename: Value, error: FileError) -> Result<Action> {
    let kind = match error.kind {
        FileErrorKind::NotFound => "&i/o-file-does-not-exist",
        FileErrorKind::AlreadyExists => "&i/o-file-already-exists",
        FileErrorKind::ReadOnly if operation == "%file-open" => "&i/o-file-is-read-only",
        FileErrorKind::ReadOnly if operation == "delete-file" => "&i/o-file-protection",
        FileErrorKind::Protection => "&i/o-file-protection",
        _ => "&i/o-filename",
    };
    let condition = vm.condition(kind, crate::vm::return_bundle([filename])?)?;
    let message = file_message(vm, &error.message)?;
    let message = vm.condition("&message", crate::vm::return_bundle([message])?)?;
    Ok(Action::Raise(
        vm.compound_condition(crate::vm::return_bundle([condition, message])?)?,
        false,
    ))
}
fn unavailable() -> Error {
    Error::try_message(
        ErrorKind::Unsupported,
        "Filesystem capability is unavailable",
    )
}
#[cfg(test)]
#[allow(dead_code)]
pub(crate) fn call(vm: &mut Vm, name: &str, args: Vec<Value>) -> Result<Action> {
    call_retained(vm, name, &args)
}

pub(crate) fn call_retained(vm: &mut Vm, name: &str, args: &[Value]) -> Result<Action> {
    let expected = match name {
        "%file-open" => 6,
        "%file-read" | "%file-write" => 4,
        "%file-associate" | "%file-seek" | "%current-port-set!" => 2,
        _ => 1,
    };
    if args.len() != expected {
        return Err(Error::try_message(
            ErrorKind::Arity,
            "File operation argument count mismatch",
        ));
    }
    if name == "%current-port-set!" {
        let index = vm.number(&args[0])?.as_index(2)?;
        let port = crate::ports::port_ref(vm, &args[1])?;
        // A dynamic-wind exit can restore a port closed in the inner extent.
        if !port.textual
            || if index == 0 {
                !port.input
            } else {
                !port.output
            }
        {
            return Err(assertion("Invalid current port"));
        }
        crate::ports::ensure_ports(vm)?;
        vm.invalidate_vm_collection();
        if index == 0 && vm.current_ports[index] != args[1] {
            vm.interaction_input = None;
        }
        vm.current_ports[index] = args[1].clone();
        return Action::return_values([Value::Unspecified]);
    }
    if matches!(name, "%file-open" | "file-exists?" | "delete-file") {
        let filename = path(vm, &args[0])?;
        if filename.contains('\0') {
            return failure(
                vm,
                name,
                args[0].clone(),
                FileError {
                    kind: FileErrorKind::Filename,
                    message: Error::try_message(ErrorKind::Io, "Invalid filename").message,
                },
            );
        }
        if name != "%file-open" {
            let fs = vm.files.filesystem.as_ref().ok_or_else(unavailable)?;
            let exists = name == "file-exists?";
            let prepared = if exists {
                None
            } else {
                Some(Action::return_values([Value::Unspecified])?)
            };
            let result = fs.query_for_vm(&filename, exists)?;
            return match result {
                Ok(_) if !exists => Ok(prepared.expect("delete result reserved")),
                Ok(v) => Action::return_values([v]),
                Err(e) => failure(vm, name, args[0].clone(), e),
            };
        }
        let direction = vm.number(&args[1])?.as_index(2)?;
        let mut options = FileOptions {
            input: direction != 1,
            output: direction != 0,
            no_create: false,
            no_fail: false,
            no_truncate: false,
        };
        let Object::Enumeration { universe, members } = vm.heap.get(&args[2])? else {
            return Err(assertion("Expected file options"));
        };
        let Object::Enumeration {
            universe: canonical,
            ..
        } = vm.heap.get(&args[5])?
        else {
            return Err(assertion("Invalid file options universe"));
        };
        if universe != canonical || members.len() != 3 {
            return Err(assertion("Expected file options universe"));
        }
        options.no_create = members[0];
        options.no_fail = members[1];
        options.no_truncate = members[2];
        if !matches!(&args[3], Value::Symbol(s) if matches!(s.as_ref(), "none" | "line" | "block"))
        {
            return Err(assertion("Expected buffer mode"));
        }
        if args[4] != Value::Boolean(false) {
            crate::codecs::transcoder(vm, &args[4])?;
        }
        if vm.files.handles.len() >= 256 {
            return Err(Error::try_message(
                ErrorKind::Restriction,
                "Open file port limit exceeded",
            ));
        }
        if vm.files.opening.is_some() {
            return Err(Error::try_message(
                ErrorKind::State,
                "File opening already in progress",
            ));
        }
        let fs = vm
            .files
            .filesystem
            .as_ref()
            .ok_or_else(unavailable)?
            .clone();
        let id = vm.files.serial;
        let next = id.checked_add(1).ok_or_else(|| {
            Error::try_message(ErrorKind::Resource, "File handle identity exhausted")
        })?;
        vm.files
            .handles
            .try_reserve(1)
            .map_err(|_| Error::allocation_failed("File handle table allocation failed"))?;
        let returned = Action::return_values([vm.num(Number::Exact(
            num_rational::BigRational::from_integer(id.into()),
        ))?])?;
        let handle = match fs.open_for_vm(&filename, options)? {
            Ok(handle) => handle,
            Err(e) => return failure(vm, name, args[0].clone(), e),
        };
        vm.files.serial = next;
        vm.files.opening = Some(Opening {
            id,
            transcode: args[4] != Value::Boolean(false),
            ready: false,
        });
        vm.files.publish_handle(
            id,
            Entry {
                handle,
                port: Value::Unspecified,
                output: options.output,
            },
        );
        return Ok(returned);
    }
    let requested_port = if let Ok(Object::Port(port)) = vm.heap.get(&args[0]) {
        Some((
            args[0].clone(),
            port.file.ok_or_else(|| assertion("Expected file port"))?,
        ))
    } else {
        None
    };
    let id = match &requested_port {
        Some((_, id)) => *id,
        None => vm.number(&args[0])?.as_index(usize::MAX)?,
    };
    if name == "%file-close" {
        if let Some(entry) = vm.files.remove_handle(id) {
            entry
                .handle
                .close()
                .map_err(|cause| close_failure(vm, entry.port, entry.output, cause))?;
        }
        return Action::return_values([Value::Unspecified]);
    }
    if name == "%file-associate" {
        let mut port = crate::ports::port(vm, &args[1])?;
        port.file = Some(id);
        crate::ports::store(vm, &args[1], port)?;
        vm.files.associate(id, args[1].clone())?;
        return Action::return_values([Value::Unspecified]);
    }
    let Some(handle_index) = vm.files.handle_index(id) else {
        if let Some((port, _)) = requested_port {
            return crate::ports::io_failure(
                vm,
                port,
                if name == "%file-read" {
                    "&i/o-read"
                } else {
                    "&i/o-write"
                },
                vec![],
                false,
            );
        }
        return Err(Error::try_message(ErrorKind::Io, "Retired file handle"));
    };
    let position = if name == "%file-seek" {
        let position = vm.number(&args[1])?.as_integer()?;
        if position.sign() == num_bigint::Sign::Minus {
            return Err(assertion("Port position must be nonnegative"));
        }
        match position.to_u64().filter(|n| *n <= i64::MAX as u64) {
            Some(n) => n,
            None => {
                let port = vm.files.handles[handle_index].1.port.clone();
                return crate::ports::io_failure(
                    vm,
                    port,
                    "&i/o-invalid-position",
                    vec![args[1].clone()],
                    false,
                );
            }
        }
    } else {
        0
    };
    let (start, count) = if matches!(name, "%file-read" | "%file-write") {
        let size = match vm.heap.get(&args[1])? {
            Object::Bytevector(bytes, mutable) if name == "%file-write" || *mutable => bytes.len(),
            _ => return Err(assertion("Expected file bytevector buffer")),
        };
        let start = vm.number(&args[2])?.as_index(size)?;
        (start, vm.number(&args[3])?.as_index(size - start)?)
    } else {
        (0, 0)
    };
    vm.charge(count as u64)?;
    let entry = &mut vm.files.handles[handle_index].1;
    let mut staged = Vec::new();
    let result = match name {
        "%file-read" | "%file-write" => {
            let Object::Bytevector(bytes, _) = vm.heap.get(&args[1])? else {
                return Err(assertion("Expected file bytevector buffer"));
            };
            let window = &bytes[start..start + count];
            if name == "%file-write" {
                entry.handle.write(window).map(|n| n as u64)
            } else {
                // 驱动报错或返回超界计数时，保留调用者的原字节。
                staged
                    .try_reserve_exact(count)
                    .map_err(|_| Error::allocation_failed("File read buffer allocation failed"))?;
                staged.extend_from_slice(window);
                entry.handle.read(&mut staged).map(|n| n as u64)
            }
        }
        "%file-position" => entry.handle.position(),
        "%file-seek" => entry.handle.seek(position).map(|_| 0),
        _ => {
            return Err(Error::try_message(
                ErrorKind::State,
                "Unknown file operation",
            ));
        }
    };
    let n = match result {
        Ok(n) => n,
        Err(_) => {
            let port = entry.port.clone();
            return crate::ports::io_failure(
                vm,
                port,
                if name == "%file-write" {
                    "&i/o-write"
                } else {
                    "&i/o-read"
                },
                vec![],
                false,
            );
        }
    };
    if matches!(name, "%file-read" | "%file-write") && n > count as u64 {
        return Err(assertion("File callback exceeded supplied buffer"));
    }
    let result = if name == "%file-seek" {
        Value::Unspecified
    } else {
        vm.num(Number::Exact(num_rational::BigRational::from_integer(
            n.into(),
        )))?
    };
    let action = Action::return_values([result])?;
    if name == "%file-read" {
        let received = n as usize;
        vm.heap.writable_bytes(&args[1])?[start..start + received]
            .copy_from_slice(&staged[..received]);
    }
    Ok(action)
}

#[cfg(all(test, feature = "std"))]
mod os_error_tests {
    use super::*;

    #[test]
    fn resolved_paths_respect_the_directory_and_trailing_separator() {
        use std::path::Path;
        let base = std::env::temp_dir();
        let files = DirectoryFiles(Some(base.clone()));
        for (name, lookup, expected) in [
            ("", true, Path::new("").to_path_buf()),
            ("nested/数据//", true, base.join("nested/数据")),
            ("nested/数据//", false, base.join("nested/数据//")),
            ("../a", true, base.join("../a")),
        ] {
            assert_eq!(
                files.resolve(name, lookup).unwrap().as_os_str(),
                expected.as_os_str()
            );
        }
        let absolute = base.join("other");
        assert_eq!(
            files
                .resolve(absolute.to_str().unwrap(), true)
                .unwrap()
                .as_os_str(),
            absolute.as_os_str()
        );
        let plain = DirectoryFiles(None);
        assert_eq!(plain.resolve("name", false).unwrap().as_os_str(), "name");
    }

    #[test]
    fn os_diagnostic_keeps_category_and_raw_number() {
        let cause = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let denied = os_error(cause);
        assert!(matches!(denied.kind, FileErrorKind::Protection));
        assert!(!denied.message.is_empty());
        let system = os_error(std::io::Error::from_raw_os_error(2));
        assert!(system.message.ends_with("(os error 2)"));
    }

    #[test]
    fn read_only_filesystem_is_distinct_from_access_denied() {
        use std::io::ErrorKind;
        assert!(matches!(
            os_error(ErrorKind::ReadOnlyFilesystem.into()).kind,
            FileErrorKind::ReadOnly
        ));
        assert!(matches!(
            os_error(ErrorKind::PermissionDenied.into()).kind,
            FileErrorKind::Protection
        ));
    }
}

#[cfg(test)]
mod transfer_tests {
    use super::*;

    struct ShortReader;

    impl FileHandle for ShortReader {
        fn read(&mut self, window: &mut [u8]) -> FileResult<usize> {
            assert_eq!(window, [11, 12, 13]);
            window.fill(42);
            Ok(1)
        }
        fn write(&mut self, _: &[u8]) -> FileResult<usize> {
            unreachable!()
        }
        fn position(&mut self) -> FileResult<u64> {
            unreachable!()
        }
        fn seek(&mut self, _: u64) -> FileResult<()> {
            unreachable!()
        }
    }

    #[test]
    fn short_file_read_exposes_only_reported_bytes_in_aliased_buffer() {
        let mut vm = Vm::default();
        vm.files.insert_handle(
            0,
            Entry {
                handle: Box::new(ShortReader),
                port: Value::Unspecified,
                output: false,
            },
        );
        let target = vm
            .heap
            .alloc(Object::Bytevector(vec![10, 11, 12, 13, 14], true))
            .unwrap();
        let id = vm.num(Number::integer(0)).unwrap();
        let start = vm.num(Number::integer(1)).unwrap();
        let count = vm.num(Number::integer(3)).unwrap();
        let reply = call(
            &mut vm,
            "%file-read",
            vec![id, target.clone(), start, count],
        )
        .unwrap();
        let Action::Return(values) = reply else {
            panic!("expected byte count")
        };
        assert_eq!(vm.number(&values[0]).unwrap(), Number::integer(1));
        assert_eq!(
            vm.heap.writable_bytes(&target).unwrap(),
            [10, 42, 12, 13, 14]
        );
    }
}

#[cfg(test)]
mod root_cursor_tests {
    use super::*;
    use crate::gc_work::TraceSink;
    use core::sync::atomic::{AtomicUsize, Ordering};
    struct Untouched(Arc<AtomicUsize>);
    impl FileHandle for Untouched {
        fn read(&mut self, _: &mut [u8]) -> FileResult<usize> {
            panic!("GC read a file")
        }
        fn write(&mut self, _: &[u8]) -> FileResult<usize> {
            panic!("GC wrote a file")
        }
        fn position(&mut self) -> FileResult<u64> {
            panic!("GC queried a file")
        }
        fn seek(&mut self, _: u64) -> FileResult<()> {
            panic!("GC sought a file")
        }
        fn close(self: Box<Self>) -> FileResult<()> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }
    fn empty() -> Session {
        Session {
            filesystem: None,
            handles: VecDeque::new(),
            opening: None,
            serial: 0,
            root_cursor: None,
        }
    }
    fn entry(id: usize, calls: &Arc<AtomicUsize>) -> Entry {
        Entry {
            handle: Box::new(Untouched(calls.clone())),
            port: Value::Object(id),
            output: false,
        }
    }
    #[test]
    fn file_handle_wraparound_preserves_sparse_lookup_removal_and_root_order() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut session = empty();
        for n in 0..128 {
            session.insert_handle(n * 2, entry(n, &calls));
        }
        for _ in 0..100 {
            session.take_next().unwrap();
        }
        for n in 128..228 {
            session.insert_handle(n * 2, entry(n, &calls));
        }
        assert!(session.remove_handle(301).is_none());
        assert_eq!(session.remove_handle(300).unwrap().port, Value::Object(150));
        session.associate(302, Value::Object(500)).unwrap();
        let mut roots = Vec::new();
        session.trace_roots(&mut roots, None).unwrap();
        let expected: Vec<_> = (100..228)
            .filter(|n| *n != 150)
            .map(|n| Value::Object(if n == 151 { 500 } else { n }))
            .collect();
        assert_eq!(roots, expected);
        for value in expected {
            assert_eq!(session.take_next().unwrap().port, value);
        }
        assert!(session.take_next().is_none());
    }
    #[test]
    fn sparse_file_roots_seek_by_key_and_never_touch_host_handles() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut session = empty();
        for id in 0..257 {
            session.insert_handle(id * 1024, entry(id, &calls));
        }
        session.insert_handle(usize::MAX, entry(257, &calls));
        session.begin_root_trace();
        let mut values = Vec::new();
        let mut rounds = 0;
        loop {
            let old = values.len();
            let done = session.advance_roots(&mut values, None).unwrap();
            assert!(values.len() - old <= 64);
            rounds += 1;
            assert_eq!(calls.load(Ordering::Relaxed), 0);
            if done {
                break;
            }
        }
        assert_eq!(rounds, 5);
        assert_eq!(values, (0..258).map(Value::Object).collect::<Vec<_>>());
        assert!(session.advance_roots(&mut values, None).unwrap());
        assert_eq!(values.len(), 258);
        drop(session);
        assert_eq!(calls.load(Ordering::Relaxed), 258);
    }
    #[test]
    fn file_publication_association_and_removal_invalidate_even_after_completion() {
        let calls = Arc::new(AtomicUsize::new(0));
        for complete in [false, true] {
            for mode in 0..4 {
                let mut session = empty();
                for id in 0..128 {
                    session.insert_handle(id, entry(id, &calls));
                }
                session.begin_root_trace();
                let mut values = Vec::new();
                assert!(!session.advance_roots(&mut values, None).unwrap());
                if complete {
                    while !session.advance_roots(&mut values, None).unwrap() {}
                }
                match mode {
                    0 => session.insert_handle(0, entry(900, &calls)),
                    1 => session.associate(0, Value::Object(901)).unwrap(),
                    2 => {
                        session.remove_handle(0);
                    }
                    _ => {
                        session.take_next();
                    }
                }
                assert_eq!(
                    session.advance_roots(&mut values, None).unwrap_err().kind,
                    ErrorKind::State
                );
                values.clear();
                session.trace_roots(&mut values, None).unwrap();
                assert_eq!(values.len(), if mode < 2 { 128 } else { 127 });
                if mode < 2 {
                    assert_eq!(values[0], Value::Object(900 + mode));
                }
            }
        }
    }
    #[test]
    fn cancelled_or_incomplete_file_root_pages_require_fresh_trace() {
        struct Fail(usize);
        impl TraceSink<Value> for Fail {
            fn push(&mut self, _: Value) {
                self.0 += 1;
            }
            fn check(&self) -> Result<()> {
                if self.0 >= 10 {
                    Err(Error::allocation_failed("file root output refused"))
                } else {
                    Ok(())
                }
            }
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let mut session = empty();
        for id in 0..128 {
            session.insert_handle(id, entry(id, &calls));
        }
        for cancelled in [false, true] {
            session.begin_root_trace();
            let token = crate::Cancellation::default();
            if cancelled {
                token.cancel();
            }
            let error = if cancelled {
                session
                    .advance_roots(&mut Vec::new(), Some(&token))
                    .unwrap_err()
            } else {
                session.advance_roots(&mut Fail(0), None).unwrap_err()
            };
            assert_eq!(
                error.kind,
                if cancelled {
                    ErrorKind::Cancelled
                } else {
                    ErrorKind::Resource
                }
            );
            assert!(session.root_cursor.as_ref().unwrap().after.is_none());
            assert_eq!(
                session
                    .advance_roots(&mut Vec::new(), None)
                    .unwrap_err()
                    .kind,
                ErrorKind::State
            );
            let mut out = Vec::new();
            session.trace_roots(&mut out, None).unwrap();
            assert_eq!(out, (0..128).map(Value::Object).collect::<Vec<_>>());
            assert_eq!(calls.load(Ordering::Relaxed), 0);
        }
    }
}
