using System;
using System.Text;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class MemoryMapProbe
{
    [StructLayout(LayoutKind.Sequential)]
    struct BasicInfo
    {
        public IntPtr Base, AllocationBase;
        public uint AllocationProtect;
        public UIntPtr Size;
        public uint State, Protect, Kind;
    }
    public sealed class Region
    {
        public ulong Address, AllocationBase, Bytes, Resident, PrivateResident, ShareableResident;
        public uint Kind, Protection;
        public string File;
    }
    public sealed class Total
    {
        public string Name;
        public ulong Committed, Resident, PrivateResident, ShareableResident;
        public int Regions;
    }
    public sealed class Report
    {
        public List<Region> Regions = new List<Region>();
        public List<Total> Types = new List<Total>();
        public List<Total> Modules = new List<Total>();
        public ulong WorkingSetPagesBytes;
        public string Method = "VirtualQueryEx committed ranges + QueryWorkingSet resident pages; 4096-byte pages. Image and mapped bytes may be shared. Private commit, resident RAM and GPU usage are different views and must not be added.";
    }
    [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr OpenProcess(uint access, bool inherit, int process);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError=true)] static extern UIntPtr VirtualQueryEx(IntPtr process, IntPtr address, out BasicInfo info, UIntPtr size);
    [DllImport("psapi.dll", SetLastError=true)] static extern bool QueryWorkingSet(IntPtr process, IntPtr buffer, uint size);
    [DllImport("psapi.dll", CharSet=CharSet.Unicode)] static extern uint GetMappedFileNameW(IntPtr process, IntPtr address, StringBuilder text, int count);

    static string Kind(uint value) { return value==0x20000?"private":value==0x40000?"mapped":value==0x1000000?"image":"other"; }
    static void Add(Total total, Region region)
    {
        total.Committed+=region.Bytes;total.Resident+=region.Resident;
        total.PrivateResident+=region.PrivateResident;total.ShareableResident+=region.ShareableResident;total.Regions++;
    }
    public static Report Read(int pid)
    {
        if(IntPtr.Size!=8)throw new InvalidOperationException("A 64-bit host is required");
        IntPtr process=OpenProcess(0x410,false,pid);
        if(process==IntPtr.Zero)throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        try
        {
            var report=new Report();ulong address=0;
            while(address<0x7fffffffffffUL)
            {
                BasicInfo info;
                if(VirtualQueryEx(process,new IntPtr((long)address),out info,new UIntPtr((uint)Marshal.SizeOf(typeof(BasicInfo)))).ToUInt64()==0)break;
                ulong start=(ulong)info.Base.ToInt64(),size=info.Size.ToUInt64();
                if(size==0||start+size<=address)break;
                if(info.State==0x1000)
                {
                    var path=new StringBuilder(2048);
                    if(info.Kind!=0x20000)GetMappedFileNameW(process,info.Base,path,path.Capacity);
                    report.Regions.Add(new Region{Address=start,AllocationBase=(ulong)info.AllocationBase.ToInt64(),Bytes=size,Kind=info.Kind,Protection=info.Protect,File=path.ToString()});
                }
                address=start+size;
            }
            int capacity=1024*1024;IntPtr buffer=IntPtr.Zero;
            try
            {
                while(true)
                {
                    buffer=Marshal.AllocHGlobal(capacity);
                    if(QueryWorkingSet(process,buffer,(uint)capacity))break;
                    int error=Marshal.GetLastWin32Error();ulong required=(ulong)Marshal.ReadIntPtr(buffer).ToInt64();
                    Marshal.FreeHGlobal(buffer);buffer=IntPtr.Zero;
                    if(error!=24||required>8000000)throw new System.ComponentModel.Win32Exception(error);
                    capacity=checked((int)(required*8+65536));
                }
                long pages=Marshal.ReadIntPtr(buffer).ToInt64();
                for(long i=0;i<pages;i++)
                {
                    ulong entry=(ulong)Marshal.ReadIntPtr(buffer,checked((int)((i+1)*8))).ToInt64();
                    ulong page=entry&~4095UL;
                    int left=0,right=report.Regions.Count-1;
                    while(left<=right)
                    {
                        int middle=(left+right)/2;var region=report.Regions[middle];
                        if(page<region.Address)right=middle-1;
                        else if(page>=region.Address+region.Bytes)left=middle+1;
                        else
                        {
                            region.Resident+=4096;
                            if((entry&0x100)!=0)region.ShareableResident+=4096;else region.PrivateResident+=4096;
                            break;
                        }
                    }
                }
                report.WorkingSetPagesBytes=(ulong)pages*4096;
            }
            finally {if(buffer!=IntPtr.Zero)Marshal.FreeHGlobal(buffer);}
            var types=new Dictionary<string,Total>();var modules=new Dictionary<string,Total>();
            foreach(var region in report.Regions)
            {
                string kind=Kind(region.Kind);Total total;
                if(!types.TryGetValue(kind,out total)){total=new Total{Name=kind};types.Add(kind,total);}Add(total,region);
                if(region.Kind==0x1000000)
                {
                    string name=region.File;
                    if(!modules.TryGetValue(name,out total)){total=new Total{Name=name};modules.Add(name,total);}Add(total,region);
                }
            }
            report.Types.AddRange(types.Values);report.Modules.AddRange(modules.Values);
            report.Modules.Sort((a,b)=>b.Resident.CompareTo(a.Resident));
            return report;
        }
        finally {CloseHandle(process);}
    }
}
