// Sample a process tree or inspect the resident pages in a directory of regular files.
#define _GNU_SOURCE
#define _DARWIN_C_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#ifdef __APPLE__
#include <libproc.h>
#include <sys/sysctl.h>
#endif

typedef unsigned long long Bytes;
typedef struct { pid_t pid, parent; } Proc;
typedef struct { dev_t dev; ino_t ino; } Key;
static Key *seen;
static size_t nseen, capacity;
static Bytes resident, logical;
static long page;
static void fail(const char *s) { perror(s); exit(125); }

static int new_file(struct stat st) {
    for (size_t i=0; i<nseen; i++)
        if (seen[i].dev==st.st_dev && seen[i].ino==st.st_ino) return 0;
    if (nseen==capacity) {
        capacity=capacity ? 2*capacity : 64;
        seen=realloc(seen,capacity*sizeof(*seen));
        if (!seen) fail("realloc");
    }
    seen[nseen++]=(Key){st.st_dev,st.st_ino};
    return 1;
}

static void visit(const char *path, int evict) {
    struct stat st;
    if (lstat(path,&st)) fail(path);
    if (S_ISDIR(st.st_mode)) {
        DIR *dir=opendir(path);
        if (!dir) fail(path);
        struct dirent *e;
        while ((e=readdir(dir))) {
            if (!strcmp(e->d_name,".") || !strcmp(e->d_name,"..")) continue;
            char *child;
            if (asprintf(&child,"%s/%s",path,e->d_name)<0) fail("asprintf");
            visit(child,evict); free(child);
        }
        closedir(dir); return;
    }
    if (!S_ISREG(st.st_mode) || !st.st_size || !new_file(st)) return;
    int fd=open(path,O_RDONLY);
    if (fd<0) fail(path);
#ifndef __APPLE__
    if (evict) {
        int rc=posix_fadvise(fd,0,0,POSIX_FADV_DONTNEED);
        if (rc) { errno=rc; fail("posix_fadvise"); }
    }
#endif
    size_t size=(size_t)st.st_size, pages=(size+page-1)/page;
    void *map=mmap(NULL,size,PROT_READ,MAP_PRIVATE,fd,0);
    if (map==MAP_FAILED) fail(path);
    unsigned char *vec=calloc(pages,1);
    if (!vec || mincore(map,size,(void *)vec)) fail("mincore");
    for (size_t i=0; i<pages; i++) if (vec[i]&1) resident+=page;
    logical+=size;
    free(vec); munmap(map,size); close(fd);
}

static size_t snapshot(Proc **out) {
#ifdef __APPLE__
    int mib[]={CTL_KERN,KERN_PROC,KERN_PROC_ALL,0};
    size_t len=0;
    if (sysctl(mib,4,NULL,&len,NULL,0)) fail("sysctl");
    len+=16384;
    struct kinfo_proc *all=malloc(len);
    if (!all || sysctl(mib,4,all,&len,NULL,0)) fail("sysctl snapshot");
    size_t n=len/sizeof(*all);
    *out=calloc(n,sizeof(Proc));
    for (size_t i=0; i<n; i++)
        (*out)[i]=(Proc){all[i].kp_proc.p_pid,all[i].kp_eproc.e_ppid};
    free(all); return n;
#else
    size_t n=0,cap=64;
    *out=calloc(cap,sizeof(Proc));
    DIR *d=opendir("/proc"); if (!d) fail("/proc");
    struct dirent *e;
    while ((e=readdir(d))) {
        char *end; long id=strtol(e->d_name,&end,10); if (*end || id<=0) continue;
        char path[64],line[2048]; snprintf(path,sizeof(path),"/proc/%ld/stat",id);
        FILE *f=fopen(path,"r"); if (!f) continue;
        char *ok=fgets(line,sizeof(line),f); fclose(f); if (!ok) continue;
        char *tail=strrchr(line,')'); int parent;
        if (!tail || sscanf(tail+1," %*c %d",&parent)!=1) continue;
        if (n==cap) { cap*=2; *out=realloc(*out,cap*sizeof(Proc)); if (!*out) fail("realloc"); }
        (*out)[n++]=(Proc){(pid_t)id,parent};
    }
    closedir(d); return n;
#endif
}

static Bytes rss(pid_t pid) {
#ifdef __APPLE__
    struct proc_taskinfo info;
    if (proc_pidinfo(pid,PROC_PIDTASKINFO,0,&info,sizeof(info))!=sizeof(info)) return 0;
    return info.pti_resident_size;
#else
    char path[64]; snprintf(path,sizeof(path),"/proc/%d/statm",pid);
    FILE *f=fopen(path,"r"); if (!f) return 0;
    unsigned long pages=0;
    if (fscanf(f,"%*s %lu",&pages)!=1) pages=0;
    fclose(f); return (Bytes)pages*page;
#endif
}

static Bytes tree(Proc *all,size_t n,pid_t pid,int *count) {
    Bytes bytes=rss(pid);
    if (bytes) (*count)++;
    for (size_t i=0; i<n; i++) if (all[i].parent==pid && all[i].pid!=pid)
        bytes+=tree(all,n,all[i].pid,count);
    return bytes;
}

int main(int argc,char **argv) {
    if (argc<3) return 125;
    page=sysconf(_SC_PAGESIZE);
    if (!strcmp(argv[1],"cache") || !strcmp(argv[1],"evict")) {
        for (int i=2;i<argc;i++) visit(argv[i],!strcmp(argv[1],"evict"));
        printf("{\"resident_bytes\":%llu,\"logical_bytes\":%llu,\"files\":%zu,\"page_bytes\":%ld}\n",resident,logical,nseen,page);
        return 0;
    }
    if (strcmp(argv[1],"run")) return 125;
    pid_t child=fork();
    if (child<0) fail("fork");
    if (!child) { execvp(argv[2],argv+2); fail(argv[2]); }
    int status=0,maxproc=0,samples=0;
    Bytes peak=0;
    while (1) {
        pid_t ended=waitpid(child,&status,WNOHANG);
        if (ended==child) break;
        if (ended<0) fail("waitpid");
        Proc *all=NULL; size_t n=snapshot(&all);
        int count=0; Bytes bytes=tree(all,n,child,&count); free(all);
        if (bytes>peak) peak=bytes;
        if (count>maxproc) maxproc=count;
        samples++; usleep(10000);
    }
    fprintf(stderr,"PROBE {\"peak_rss_bytes\":%llu,\"max_processes\":%d,\"samples\":%d}\n",peak,maxproc,samples);
    return WIFEXITED(status) ? WEXITSTATUS(status) : 128+WTERMSIG(status);
}
