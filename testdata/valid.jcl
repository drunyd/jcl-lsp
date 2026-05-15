//MYJOB   JOB  (ACCTINFO,'Programmer'),CLASS=A,MSGCLASS=X
//*
//*  VALID JCL: A complete job with a step and DD
//*
//STEP1   EXEC PGM=IEFBR14
//DD1     DD   DSN=MY.DATA,DISP=SHR,UNIT=SYSDA
//*
//STEP2   EXEC PROC=MYPROC
//DD2     DD   DUMMY
